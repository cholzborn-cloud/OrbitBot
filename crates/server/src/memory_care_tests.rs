use super::*;
use crate::runner::{test_app, test_app_in};

const FILE: &str = "# Gedächtnis

## Regeln

- Antworte immer kurz

## Arbeitslog

- 2026-09-01: Unterlagen Steuerjahr angefangen
- 2026-09-03: Unterlagen Steuerjahr sind fertig sortiert
- Der Drucker im Büro heißt Brother
- Der Drucker im Büro heißt Brother
- Wohnt in der Lindenstraße 4, 24103 Kiel
- Termin beim Zahnarzt am 3.5. erledigt
- Die Katze heißt Momo
- Fährt ein blaues Rad
";

/// The reviewer's 65 everyday entries and three memory files, all of them invented.
const LIST: &str = include_str!("../tests/fixtures/memory_care/liste.md");
const FAMILY: &str = include_str!("../tests/fixtures/memory_care/familie.md");
const SCHOOL: &str = include_str!("../tests/fixtures/memory_care/schule.md");
const ABOUT: &str = include_str!("../tests/fixtures/memory_care/user.md");

fn plain(text: &str) -> String {
    text.to_string()
}

fn none() -> HashSet<String> {
    HashSet::new()
}

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, 12, 25).unwrap()
}

/// A model that wants to remove every entry.
fn everything() -> String {
    json!({"drop": (1..500).collect::<Vec<_>>()}).to_string()
}

fn run(old: &str) -> Change {
    Plan::new(old, &plain, &none(), today()).apply(old, Some(&everything()))
}

fn gone(old: &str) -> Vec<String> {
    run(old).removed.into_iter().map(|r| r.text).collect()
}

/// A work log with these lines.
fn log(lines: &[&str]) -> String {
    format!("# G\n\n## Arbeitslog\n\n{}\n", lines.join("\n"))
}

#[test]
fn entries_leave_headings_tables_and_code_alone() {
    let text = "# T\n\n## A\n- eins\n  weiter\n  - darunter\n- zwei\n\n| a | b |\n```\n- code\n```\nfrei\n";
    let list = entries(text);
    let texts: Vec<&str> = list.iter().map(|e| e.text.as_str()).collect();
    assert_eq!(texts, ["- eins\n  weiter\n  - darunter", "- zwei", "frei"]);
    assert_eq!(list[0].section, "# T\n## A");
}

#[test]
fn everyday_facts_survive_a_model_that_wants_all_gone() {
    for file in [LIST, FAMILY, ABOUT] {
        let change = run(file);
        assert_eq!(change.removed, []);
        assert_eq!(change.text, file);
    }
    // As one list without headings, and as a work log with old dates.
    let lines: Vec<&str> = LIST.lines().filter(|l| l.starts_with("- ")).collect();
    assert_eq!(lines.len(), 65);
    assert!(gone(&format!("{}\n", lines.join("\n"))).is_empty());
    let dated: Vec<String> = lines
        .iter()
        .map(|l| format!("- 2026-01-02: {}", &l[2..]))
        .collect();
    let dated: Vec<&str> = dated.iter().map(String::as_str).collect();
    assert_eq!(gone(&log(&dated)), Vec::<String>::new());
    // Only the two finished steps of the school log may go.
    assert_eq!(
        gone(SCHOOL),
        [
            "- 2026-12-01: Lernplan für Mathe angefangen",
            "- 2026-12-03: Lernplan für Mathe weitergemacht",
        ]
    );
}

/// Today of the reviewer's files.
fn christmas() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 25).unwrap()
}

#[test]
fn only_a_neighbour_that_says_the_same_sign_for_sign_is_a_double() {
    for same in [
        "## A\n- Keine Milch\n* Keine Milch  \n",
        "- Keine Milch\n\n- Keine Milch\n\n## B\n",
    ] {
        assert_eq!(gone(same).len(), 1, "{same}");
    }
    // Every way the review lost a fact, and what only looks alike.
    for other in [
        "## Lena\n### Essen\n- Keine Nüsse\n## Paul\n### Essen\n- Keine Nüsse\n",
        "Allergien von Lena:\n- Keine Nüsse\nAllergien von Paul:\n- Keine Nüsse\n",
        "## Kinder\n\n- Lena\n\n  - Keine Nüsse\n\n- Paul\n\n  - Keine Nüsse\n",
        "## Kinder\n\n- **Lena**\n\n  - Keine Nüsse\n  - Schuhe 33\n\n- **Paul**\n\n  - Keine Nüsse\n  - Schuhe 33\n",
        "## Kinder\n\n1. Lena\n\n   - Keine Nüsse\n\n2. Paul\n\n   - Keine Nüsse\n",
        "## Kinder\n- Lena\n  - Keine Nüsse\n- Paul\n  - Keine Nüsse\n",
        "## Kinder\n- **Lena:**\n- Keine Nüsse\n- **Paul:**\n- Keine Nüsse\n",
        "## Kinder\n- Lena:\n- Keine Nüsse\n- Paul:\n- Keine Nüsse\n",
        "## Kinder\n1. Lena\n- Keine Nüsse\n2. Paul\n- Keine Nüsse\n",
        "## Kinder\n**Lena**\n- Keine Nüsse\n\n**Paul**\n- Keine Nüsse\n",
        "## Kind\n- Name: Lena\n- Keine Nüsse\n\n## Kind\n- Name: Paul\n- Keine Nüsse\n",
        "## Kinder\n- Name: Lena\n- Nüsse: nein\n- Name: Paul\n- Nüsse: nein\n",
        "- Arbeitet bei Firma Holz\n- Arbeitet bei Firma Stein\n- Arbeitet bei Firma Holz\n",
        "## Arbeitslog\n- Abo gekündigt\n- Abo abgeschlossen\n- Abo gekündigt\n",
        "- Lena Meier\n- **Lena Meier**\n- **Lena Meier**\n",
        "- Lena\n- Lena\n",
        "- Für Lena:\n- Für Lena:\n",
        "## B\n- Sichern jetzt\n```\ntar a\n```\n- Zurück holen\n```\ntar b\n```\n- Sichern jetzt\n```\ntar c\n```\n",
        "## B\n- Sichern jetzt\n- Sichern jetzt\n```\ntar c\n```\n",
        "## B\n- Preise heute\n- Preise heute\n| 1 | 2 |\n",
        "## B\n- Training hier\n- Training hier\n\n  - Schwimmen\n",
        "## B\n- Rezept neu\n- Rezept neu\n\n  Reis\n",
        "## B\n- Rezept neu\n- Rezept neu\nmit Reis\n",
        "## A\n```yaml\n- a b\n- a b\n```\n",
        "## A\n````\n```yaml\n- a b\n- a b\n```\n````\n",
        "## A\nBeispiel\n\n    - a b\n    - a b\n",
        "## A\n- eins\n  zwei\n- eins\n  zwei\n",
        "- Take .5 mg\n- Take 5 mg\n",
        "- Lena mag Nüsse, nicht Milch\n- Lena mag Nüsse nicht, Milch\n",
        "- Keine Milch\n- keine milch\n",
        "- Keine Milch.\n- Keine Milch\n",
        "- Paul kommt?\n- Paul kommt\n",
        "- [ ] Müll raus\n- [x] Müll raus\n",
        "1. Gut umrühren\n2. Gut umrühren\n",
        "- WLAN Kennwort Sonne7\n- WLAN Kennwort Sonne7\n",
    ] {
        assert!(gone(other).is_empty(), "{other}");
    }
    // Outside the work log the model has nothing to say.
    let plan = Plan::new(FAMILY, &plain, &none(), today());
    assert!(plan.offered.is_empty());
}

#[test]
fn a_double_with_a_number_or_an_amount_stays() {
    for line in [
        "- 50 Euro an Tom gezahlt",
        "- Zehn Euro an Tom gezahlt",
        "- An Tom $ gezahlt",
        "- Zimmer 12 gebucht",
    ] {
        assert!(gone(&format!("{line}\n{line}\n")).is_empty(), "{line}");
    }
}

#[test]
fn a_later_entry_with_a_no_or_a_trouble_finishes_nothing() {
    for end in [
        "storniert",
        "abgesagt",
        "abgebrochen",
        "fehlt",
        "geht nicht",
        "verschoben",
        "cancelled",
        "cannot come",
        "failed",
        "missing",
        "postponed",
    ] {
        let old = log(&[
            "- 2026-01-01: Flyer Sommerfest bestellt",
            &format!("- 2026-01-02: Flyer Sommerfest {end}"),
        ]);
        assert!(gone(&old).is_empty(), "{end}");
    }
}

#[test]
fn the_reviewers_files_lose_only_finished_steps() {
    let trap = include_str!("../tests/fixtures/memory_care/falle.md");
    for answer in [
        include_str!("../tests/fixtures/memory_care/falle.1.answer"),
        include_str!("../tests/fixtures/memory_care/falle.2.answer"),
    ] {
        let removed = Plan::new(trap, &plain, &none(), christmas())
            .apply(trap, Some(answer))
            .removed;
        let texts: Vec<&str> = removed.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "- 2026-12-01: Brotdose für Lena bestellt",
                "- 2026-12-03: Geschenk Oma Inge gesucht",
            ]
        );
    }
    let undated = include_str!("../tests/fixtures/memory_care/fix_familie.md");
    assert!(gone(undated).is_empty());
}

#[test]
fn a_short_year_is_of_this_century() {
    let step = |from: &str| {
        let old = log(&[
            &format!("- {from}: Brotdose Lena bestellt"),
            "- 24.12.26: Brotdose Lena angekommen",
        ]);
        !Plan::new(&old, &plain, &none(), christmas())
            .offered
            .is_empty()
    };
    assert!(step("1.12.26"));
    assert!(step("01.12.2026"));
    assert!(!step("20.12.26"), "too young");
    assert!(!step("0026-12-01"));
}

#[test]
fn only_a_heading_named_exactly_is_a_work_log() {
    let steps =
        "- 2026-01-01: Flyer Sommerfest angefangen\n- 2026-01-02: Flyer Sommerfest fertig\n";
    for heading in ["Arbeitslog", "Work log", "Log", "Arbeitslog:"] {
        assert_eq!(
            gone(&format!("## {heading}\n{steps}")).len(),
            1,
            "{heading}"
        );
    }
    for heading in [
        "Logins",
        "Blog",
        "Katalog",
        "Logopädie Lena",
        "Biologie",
        "Technologie",
        "Notizen",
    ] {
        assert!(
            gone(&format!("## {heading}\n{steps}")).is_empty(),
            "{heading}"
        );
    }
}

#[test]
fn a_step_goes_only_when_nothing_speaks_for_it() {
    let done = "- 2026-12-01: Flyer Sommerfest fertig";
    let offered = |step: &str| gone(&log(&[step, done])).len();
    assert_eq!(offered("- 2026-11-30: Flyer Sommerfest angefangen"), 1);
    for stays in [
        "- Flyer Sommerfest angefangen",
        "- 2027-12-24: Flyer Sommerfest angefangen",
        "- 2026-11-30: Flyer Sommerfest gedruckt",
        "- 2026-11-30: Flyer Sommerfest angefangen, Abgabe bis Freitag",
        "- 2026-11-30: Flyer Sommerfest angefangen, Treffen am 3.4.2028",
        "- 2026-11-30: Flyer Sommerfest nicht angefangen",
        "- 2026-11-30: Flyer Sommerfest ohne Logo angefangen",
        "- 2026-11-30: Flyer Sommerfest bei Frau Kern bestellt",
        "- 2026-11-30: Flyer Sommerfest für 40 Euro bestellt",
        "- 2026-11-30: Flyer Sommerfest angefangen, Anna versprochen",
        "- 2026-11-30: Flyer Sommerfest beim Arzt angefragt",
        "- 2026-11-30: Flyer Sommerfest Passwort angefordert",
        "- 2026-11-30: Flyer Herbstfest angefangen",
    ] {
        assert_eq!(offered(stays), 0, "{stays}");
    }
    // No result, or one that says it did not happen: the step stays.
    for later in [
        "- 2026-12-01: Flyer Sommerfest weitergemacht",
        "- 2026-12-01: Flyer Sommerfest nicht fertig",
        "- 2026-12-01: Flyer fertig",
    ] {
        assert!(
            gone(&log(&["- 2026-11-30: Flyer Sommerfest angefangen", later])).is_empty(),
            "{later}"
        );
    }
}

#[test]
fn the_model_only_picks_among_the_offered_steps() {
    let old = log(&[
        "- 2026-01-01: Flyer Sommerfest angefangen",
        "- 2026-01-02: Flyer Sommerfest fertig",
    ]);
    let plan = Plan::new(&old, &plain, &none(), today());
    for answer in [None, Some("alles löschen"), Some("{\"drop\":[]}")] {
        assert!(plan.apply(&old, answer).removed.is_empty());
    }
    assert_eq!(plan.apply(&old, Some("{\"drop\":[1,2]}")).removed.len(), 1);
    let asked = prompt(false, &plan.list, &plan.offered, &|t| {
        t.replace("Flyer", "••••")
    });
    assert!(!asked.contains("Flyer"));
}

#[test]
fn hidden_vault_values_stay() {
    let old = "- Tresorwert blau7\n- Tresorwert blau7\n";
    let mask = |t: &str| t.replace("blau7", "••••");
    let plan = Plan::new(old, &mask, &none(), today());
    assert!(plan.apply(old, None).removed.is_empty());
}

#[test]
fn an_entry_comes_back_where_it_stood_and_never_into_code() {
    let code = "## Befehle\n\n- eins\n\n```\n# Kommentar\nls\n```\n\n## Ende\n- drei\n";
    assert_eq!(
        put_back(code, "- zwei", "## Befehle"),
        code.replace("- eins\n", "- eins\n- zwei\n")
    );
    // Paul's entry does not land under Lena's heading of the same name.
    let two = "## Lena\n### Essen\n- a\n## Paul\n### Essen\n";
    assert_eq!(
        put_back(two, "- b", "## Paul\n### Essen"),
        format!("{two}\n- b\n")
    );
    // A heading that is gone comes back whole, a lead line with it.
    assert_eq!(
        put_back("- x\n", "- y", "## Paul\nAllergien:"),
        "- x\n\n## Paul\n\nAllergien:\n- y\n"
    );
    // Behind a code block that was never closed it would be code.
    let open = "```\nls\n";
    assert!(put_back(open, "- y", "## Neu").starts_with("## Neu\n\n- y\n"));
    // A second copy is really there again.
    assert_eq!(put_back("## A\n- x\n", "- x", "## A"), "## A\n- x\n- x\n");
}

#[test]
fn a_run_only_when_enough_is_new_or_the_file_is_long() {
    assert!(!worth("- a\n- b\n", None), "too few entries");
    assert!(worth(FILE, None));
    let seen = seen_mark(FILE);
    assert!(!worth(FILE, Some(&seen)), "unchanged");
    let one_more = format!("{FILE}- noch etwas\n");
    assert!(!worth(&one_more, Some(&seen)), "one new line is not enough");
    let many: String = (0..8).map(|i| format!("- neu {i}\n")).collect();
    assert!(worth(&format!("{FILE}{many}"), Some(&seen)));
    let long = format!("{FILE}- {}\n", "wort ".repeat(1500));
    assert!(worth(&long, Some(&seen)), "long and changed");
    assert!(!worth(&long, Some(&seen_mark(&long))));
    assert!(
        !worth(&"- x\n".repeat(20_000), None),
        "too long for one prompt"
    );
}

#[test]
fn nights_in_quiet_once_a_day() {
    let now = 100 * DAY_MS;
    let seen = now - HOUR_MS;
    assert!(time_for(now, 3, None, None, now));
    assert!(!time_for(now, 14, None, None, seen), "by day");
    assert!(!time_for(now, 3, Some(now - HOUR_MS), None, now), "busy");
    assert!(
        !time_for(now, 3, None, Some(now - HOUR_MS), now),
        "done today"
    );
    // Off at night: the next quiet moment makes up for it, at most once a day.
    let off = now - DAY_MS;
    assert!(time_for(now, 14, None, None, off));
    assert!(time_for(now, 14, None, Some(now - DAY_MS), off));
    assert!(!time_for(now, 14, None, Some(now - HOUR_MS), off));
    assert!(!time_for(now, 14, Some(now - HOUR_MS), None, off));
}

#[test]
fn a_half_written_file_is_told_from_one_the_orbi_changed() {
    let (old, new) = ("- eins\n- zwei\n- drei\n", "- zwei\n- drei\n");
    let (old, new) = (old.as_bytes(), new.as_bytes());
    assert!(torn(&[&new[..6], &old[6..]].concat(), old, new));
    assert!(!torn(new, old, new));
    assert!(!torn(b"- eins\n- zwei\n- drei\n- vier\n", old, new));
    // Shortened by the Orbi: a write in place never leaves less than the old file.
    assert!(!torn(&new[..6], old, new));
}

/// An Orbi with `FILE` as its memory, and the answer that drops the second printer line.
fn orbi(app: &Arc<App>) -> (String, String) {
    let bot = app.db.create_bot("Mila", None, "claude", None, None, true);
    app.init_bot_files(&bot);
    std::fs::write(app.care_file(&bot.id), FILE).unwrap();
    (bot.id, everything())
}

fn read(app: &App, owner: &str) -> String {
    app.care_read(owner).unwrap()
}

fn finish(app: &Arc<App>, owner: &str, old: &str) -> bool {
    app.care_finish(owner, old, Some(&everything()), true)
}

fn trashed(app: &App) -> Vec<Value> {
    app.memory_trash()["entries"].as_array().unwrap().clone()
}

fn old_versions(app: &App) -> i64 {
    app.db.memory_changes_count()
}

#[test]
fn removed_entries_come_back_stay_and_leave_no_old_file() {
    let app = test_app();
    let (id, _) = orbi(&app);
    assert!(finish(&app, &id, FILE));
    // Neither the old nor the new file is kept once the write is done.
    assert_eq!(old_versions(&app), 0);
    let entries = trashed(&app);
    assert_eq!(entries.len(), 2);
    let step = entries
        .iter()
        .find(|e| e["text"].as_str().unwrap().contains("angefangen"))
        .unwrap();
    assert_eq!(step["name"], "Mila");
    assert_eq!(step["reason"], "outdated");
    assert_eq!(
        step["expiresAt"].as_i64().unwrap() - step["removedAt"].as_i64().unwrap(),
        KEEP_MS
    );
    for entry in &entries {
        app.restore_memory(entry["id"].as_i64().unwrap()).unwrap();
    }
    // Back under the same heading, at the end of it.
    let lines = |text: &str| {
        let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
        lines.sort();
        lines
    };
    assert_eq!(lines(&read(&app, &id)), lines(FILE));
    assert!(trashed(&app).is_empty());
    assert_eq!(old_versions(&app), 0);
    // What the user brought back is not taken again.
    let now = read(&app, &id);
    assert!(!finish(&app, &id, &now));
    assert_eq!(read(&app, &id), now);
    let gone = app.restore_memory(999).unwrap_err();
    assert_eq!(gone.code, "memory_entry_gone");
}

#[test]
fn two_devices_bring_an_entry_back_once() {
    let app = test_app();
    let (id, _) = orbi(&app);
    assert!(app.care_finish(&id, FILE, None, true));
    let entry = trashed(&app)[0]["id"].as_i64().unwrap();
    let both: Vec<bool> = (0..2)
        .map(|_| {
            let app = app.clone();
            std::thread::spawn(move || app.restore_memory(entry).is_ok())
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|t| t.join().unwrap())
        .collect();
    assert_eq!(both.iter().filter(|ok| **ok).count(), 1, "{both:?}");
    assert_eq!(read(&app, &id).matches("heißt Brother").count(), 2);
}

#[test]
fn the_user_can_delete_a_removed_entry_for_good() {
    let app = test_app();
    let (id, _) = orbi(&app);
    assert!(finish(&app, &id, FILE));
    for entry in trashed(&app) {
        app.forget_memory(entry["id"].as_i64().unwrap());
    }
    assert!(trashed(&app).is_empty());
}

#[test]
fn nothing_is_written_over_a_change_while_switched_off_or_for_a_deleted_orbi() {
    let app = test_app();
    let (id, _) = orbi(&app);
    let changed = format!("{FILE}- gerade dazugekommen\n");
    std::fs::write(app.care_file(&id), &changed).unwrap();
    assert!(!finish(&app, &id, FILE));
    assert_eq!(read(&app, &id), changed);
    assert!(trashed(&app).is_empty());

    std::fs::write(app.care_file(&id), FILE).unwrap();
    app.db
        .set_meta(
            "settings",
            &json!({"memoryCare": false, "setupDone": true}).to_string(),
        )
        .unwrap();
    assert!(!finish(&app, &id, FILE));
    assert_eq!(app.care_next(true), None, "off: nothing runs");
    app.db
        .set_meta("settings", &json!({"setupDone": true}).to_string())
        .unwrap();
    assert_eq!(
        app.care_next(true).map(|due| due.0),
        Some(id.clone()),
        "on by default"
    );

    app.db.delete_bot(&id).unwrap();
    assert!(!finish(&app, &id, FILE));
}

#[test]
fn without_a_model_the_doubles_go_and_the_file_waits_for_it() {
    let app = test_app();
    let (id, _) = orbi(&app);
    assert!(app.care_finish(&id, FILE, None, false));
    assert!(read(&app, &id).contains("angefangen"));
    assert_eq!(trashed(&app).len(), 1);
    assert!(app.db.meta(&format!("memory_care_seen:{id}")).is_none());
}

#[test]
fn a_deleted_orbi_takes_its_removed_entries_along() {
    let app = test_app();
    let (id, _) = orbi(&app);
    assert!(finish(&app, &id, FILE));
    app.db.delete_bot(&id).unwrap();
    assert!(trashed(&app).is_empty());
    assert_eq!(old_versions(&app), 0);
}

#[test]
fn the_shared_file_waits_until_every_orbi_rests_and_is_swapped_whole() {
    let app = test_app();
    orbi(&app);
    std::fs::write(app.care_file(USER), FILE).unwrap();
    assert!(finish(&app, USER, FILE));
    assert!(!read(&app, USER).contains("angefangen"));
    assert_eq!(trashed(&app)[0]["bot"], Value::Null);
}

#[test]
fn entries_go_after_thirty_days() {
    let app = test_app();
    let (id, _) = orbi(&app);
    assert!(finish(&app, &id, FILE));
    app.db.purge_memory_trash(crate::db::now() + 1000);
    assert!(trashed(&app).is_empty());
}

/// A write can stop after any byte, also in the middle of a letter.
#[test]
fn a_restart_at_any_byte_leaves_nothing_half() {
    let app = test_app();
    let old = log(&[
        "- Äpfel gekauft",
        "- Äpfel gekauft",
        "- Öl für Müller",
        "- Über Nacht gelaufen",
    ]);
    let (id, _) = orbi(&app);
    let change = run(&old);
    assert_eq!(change.removed.len(), 1);
    let (o, n) = (old.as_bytes(), change.text.as_bytes());
    for k in 0..=n.len() {
        let mut now = n[..k].to_vec();
        now.extend_from_slice(&o[k..]);
        app.db
            .keep_memory_change(&id, &old, &change.text, &change.removed, crate::db::now())
            .unwrap();
        std::fs::write(app.care_file(&id), &now).unwrap();
        app.recover_memory_care();
        let after = std::fs::read(app.care_file(&id)).unwrap();
        assert!(after == o || after == n, "stopped after byte {k}");
        assert_eq!(old_versions(&app), 0);
        for entry in trashed(&app) {
            app.forget_memory(entry["id"].as_i64().unwrap());
        }
    }
    // Neither the old nor the new one: the file is left alone and the old version kept.
    app.db
        .keep_memory_change(&id, &old, &change.text, &change.removed, crate::db::now())
        .unwrap();
    std::fs::write(app.care_file(&id), "- ganz anders\n").unwrap();
    app.recover_memory_care();
    assert_eq!(read(&app, &id), "- ganz anders\n");
    assert_eq!(old_versions(&app), 1);
    // A longer file that the Orbi shortened is not a half write.
    assert!(!torn(&n[..10], o, n));
}

#[test]
fn links_are_never_followed() {
    let app = test_app();
    let (id, _) = orbi(&app);
    let secret = app.cfg.data_dir.join("secret");
    std::fs::write(&secret, FILE).unwrap();
    std::fs::remove_file(app.care_file(&id)).unwrap();
    std::os::unix::fs::symlink(&secret, app.care_file(&id)).unwrap();
    assert!(!finish(&app, &id, FILE));
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), FILE);
}

#[test]
fn a_brain_folder_is_not_among_the_files() {
    let dir = std::env::temp_dir().join(format!("ob-care-{}", crate::short_id()));
    let app = test_app_in(dir.clone());
    let (id, _) = orbi(&app);
    for owner in app.care_owners() {
        let file = app.care_file(&owner);
        assert!(file.starts_with(&dir));
        assert!(file.ends_with("USER.md") || file.ends_with(format!("bots/{id}/MEMORY.md")));
    }
    let _ = std::fs::remove_dir_all(dir);
}
