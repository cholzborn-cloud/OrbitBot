//! Orbi asks first only before spending money, sending messages in the user's name, permanent
//! deletion and publishing for everyone. Credentials, system changes, permanent changes and
//! calendar reads are still classified (their reasons stay for "Erst fragen" rules) but make no
//! card by default (`RiskReason::asks_by_default`). Everything else runs without asking.

mod asked;
mod auto;
mod bash;
mod browser;
mod connector;
mod cover;
mod deleted;
mod escape;
mod exact;
mod looks;
mod mac;
mod macrun;
mod order;
mod own;
mod private;
mod rebuilt;
mod said;
mod scripts;
mod spelling;
mod talk;
mod ui_step;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_asked;
#[cfg(test)]
mod tests_auto;
#[cfg(test)]
mod tests_carried;
#[cfg(test)]
mod tests_cover;
#[cfg(test)]
mod tests_leaving;
#[cfg(test)]
mod tests_logins;
#[cfg(test)]
mod tests_order;
#[cfg(test)]
mod tests_sends;
#[cfg(test)]
mod tests_spelling;
#[cfg(test)]
mod tests_step7;
#[cfg(test)]
mod tests_targets;

pub use asked::{still_wants_to_be_asked, wants_to_be_asked};
pub use auto::{Auto, auto_verdict, orders_the_thing};
pub use bash::classify_bash;
pub use browser::classify_browser;
pub use connector::looks_like_secret;
pub use connector::{
    BCC_KEYS, BODY_KEYS, CC_KEYS, GUEST_KEYS, SUBJECT_KEYS, TO_KEYS, argument_key, guests,
};
pub use connector::{runs_other_tools, tool_only_reads};
pub use cover::{COVERED, cover_secrets, cover_words, names_secret, show_hidden};
pub use escape::{
    ALWAYS_KIND, APP_KIND, ESCAPE_KIND, Escape, FOREIGN_LOGIN_KIND, SCRIPT_KIND, SYSTEM_PATH,
    asks_in_every_mode, is_bounded_escape, leaves_sandbox, mac_app_only_writes, mac_escape_app,
    mac_escape_path, mac_escape_run, mac_escape_ui, with_escape, with_unread_script,
};
pub use exact::{NotExact, exact_command, hidden_char};
pub use looks::tool_only_looks;
pub use macrun::{
    BACKUP_FOLDER, FREE_FOLDERS, MacOverwrite, UNKNOWN_TARGETS, classify_mac_overwrite,
    classify_mac_run, classify_mac_run_in, classify_mac_ui, classify_screen, is_mac_ui_discovery,
    mac_backup_script, mac_overwrite_card, mac_path_exists_script, mac_unsure_card,
    mac_write_check,
};
pub use own::{MacFolders, reaches_orbitbot, tool_reaches_orbitbot, ui_reaches_orbitbot};
pub use private::{
    Carried, Packed, Source, carried_files, classify_mac_pull, classify_mac_ui_private,
    holds_logins, is_archive, mac_ui_apps_of, mac_ui_targets, sends_logins, sent_archives,
    sent_folders, with_login_files, with_logins, with_unread_archive,
};
pub use private::{
    goes_online, is_private_load, loads_with, private_load, private_script, reads_private,
    sends_to, written_scripts,
};
pub use rebuilt::{HARMLESS_PLACE, Rebuilt, rebuilt};
pub use scripts::{
    Inner, MOST_SCRIPT, NO_SCRIPT, ScriptStart, inline_script, inner_commands, runs_after_others,
    script_read_command, script_starts_of, written_texts,
};
use serde_json::{Value, json};
pub use ui_step::{
    UiAct, UiElement, UiVerdict, classify_mac_ui_element, classify_mac_ui_sends,
    mac_ui_in_terminal, mac_ui_types, ui_bundle_blocked, ui_key, ui_step,
};

use RiskReason::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiskReason {
    Money,
    Publish,
    Message,
    Delete,
    Credentials,
    System,
    Permanent,
    Calendar,
    Private,
}

impl RiskReason {
    pub const ALL: [Self; 9] = [
        Money,
        Publish,
        Message,
        Delete,
        Credentials,
        System,
        Permanent,
        Calendar,
        Private,
    ];

    /// How severe a reason is; lower is worse. A command with several parts takes the card
    /// reason of its worst part: geld > loeschen > nachricht > veroeffentlichen > the rest.
    pub fn rank(&self) -> u8 {
        match self {
            Money => 0,
            Delete => 1,
            Message => 2,
            Publish => 3,
            Private => 4,
            System => 5,
            Credentials => 6,
            Permanent => 7,
            Calendar => 8,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Money => "geld",
            Publish => "veroeffentlichen",
            Message => "nachricht",
            Delete => "loeschen",
            Credentials => "geheimnis",
            System => "system",
            Permanent => "dauerhaft",
            Calendar => "kalender",
            Private => "privat",
        }
    }

    pub fn label_de(&self) -> &'static str {
        match self {
            Money => "Geld ausgeben",
            Publish => "Veröffentlichen",
            Message => "Nachricht in deinem Namen",
            Delete => "Endgültig löschen",
            Credentials => "Zugangsdaten",
            System => "Systemeingriff",
            Permanent => "Dauerhafte Änderung",
            Calendar => "Kalender lesen",
            Private => "Private Daten lesen",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|reason| reason.as_str() == s)
    }

    /// Whether this reason makes a card without any rule. Only the cases the user cares about
    /// do: spending money, sending in their name, deleting for good, publishing for everyone and
    /// reading their private data on the Mac without being asked for it. `geheimnis`, `dauerhaft`, `kalender` and `system` run without a card (2026-12-16);
    /// an "Erst fragen" rule of the user still forces one, and the reasons stay for those rules.
    pub fn asks_by_default(&self) -> bool {
        matches!(self, Money | Publish | Message | Delete | Private)
    }

    /// Whether an "always allow" rule may exist for this reason. Money, permanent deletion,
    /// sending or publishing in the user's name and account or security settings are always
    /// decided one by one; only "ask first" rules are possible for them.
    pub fn can_be_always_allowed(&self) -> bool {
        matches!(self, Credentials | System | Permanent | Calendar | Private)
    }

    /// Reasons that can never be always allowed (see `can_be_always_allowed`).
    pub fn never_always_allowed() -> impl Iterator<Item = &'static str> {
        Self::ALL
            .into_iter()
            .filter(|reason| !reason.can_be_always_allowed())
            .map(|reason| reason.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Risk {
    Free,
    Ask {
        reason: RiskReason,
        kind: String,
        text: String,
        detail: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ActionPart {
    reason: RiskReason,
    targets: Vec<Vec<String>>,
}

impl ActionPart {
    fn new(reason: RiskReason, targets: Vec<Vec<String>>) -> Self {
        Self { reason, targets }
    }
}

/// The kind of a publication that stays private (a draft, a preview): it is classified as
/// publishing so that an "Erst fragen" rule for `veroeffentlichen` still finds it, but it makes
/// no card by default. No kind built from outside text may contain `|` (see `connector`).
pub(crate) const PRIVATE_MARK: &str = "|private";

/// Whether `risk` makes a card without any rule: its reason asks by default and it is not a
/// private publication.
pub fn asks_by_default(risk: &Risk) -> bool {
    match risk {
        Risk::Free => false,
        Risk::Ask { reason, kind, .. } => {
            kind.starts_with(APP_KIND) || reason.asks_by_default() && !kind.ends_with(PRIVATE_MARK)
        }
    }
}

/// The parts of a risk: one per action found, with its targets (read back from the detail).
fn parts_of(risk: &Risk) -> Vec<ActionPart> {
    let Risk::Ask { reason, detail, .. } = risk else {
        return vec![];
    };
    let mut parts: Vec<ActionPart> = detail
        .as_deref()
        .and_then(|detail| detail.rsplit_once(PARTS_HEADING))
        .map(|(_, lines)| {
            lines
                .lines()
                .filter_map(|line| {
                    let (label, targets) = line.split_once(": ")?;
                    let reason = RiskReason::ALL
                        .into_iter()
                        .find(|reason| reason.label_de() == label)?;
                    Some(ActionPart::new(reason, serde_json::from_str(targets).ok()?))
                })
                .collect()
        })
        .unwrap_or_default();
    if parts.is_empty() {
        parts.push(ActionPart::new(*reason, vec![]));
    }
    parts
}

/// Every reason found in a command, the card's own reason first. "Erst fragen" rules match any
/// of them, not only the top one.
pub fn risk_reasons(risk: &Risk) -> Vec<RiskReason> {
    let Risk::Ask { reason, .. } = risk else {
        return vec![];
    };
    let mut reasons = vec![*reason];
    for part in parts_of(risk) {
        if !reasons.contains(&part.reason) {
            reasons.push(part.reason);
        }
    }
    reasons
}

/// Whether every reason found in `risk` is one of `allowed`: a later action may not ask for
/// more than the user saw when they allowed it (ADR 34).
pub fn reasons_within(risk: &Risk, allowed: &[RiskReason]) -> bool {
    risk_reasons(risk)
        .iter()
        .all(|reason| allowed.contains(reason))
}

/// One risk out of all the parts of a command: the card reason is the most severe one found, the
/// targets are the union of every part's targets, and a GUI part (`mac_ui:`) keeps the card from
/// ever being waived. Free only when every part is free.
pub fn merge(risks: impl IntoIterator<Item = Risk>) -> Risk {
    let mut risks: Vec<Risk> = risks
        .into_iter()
        .filter(|risk| *risk != Risk::Free)
        .collect();
    if risks.len() < 2 {
        return risks.pop().unwrap_or(Risk::Free);
    }
    let order = |risk: &Risk| match risk {
        Risk::Ask { reason, kind, .. } => (reason.rank(), kind.ends_with(PRIVATE_MARK)),
        Risk::Free => (u8::MAX, true),
    };
    let top = (0..risks.len())
        .min_by_key(|index| order(&risks[*index]))
        .unwrap_or(0);
    let gui = risks.iter().find_map(|risk| match risk {
        Risk::Ask { kind, .. } if kind.starts_with("mac_ui:") => Some(()),
        _ => None,
    });
    let mut parts: Vec<ActionPart> = Vec::new();
    for part in risks.iter().flat_map(parts_of) {
        if !parts.contains(&part) {
            parts.push(part);
        }
    }
    parts.sort_by_key(|part| part.reason.rank());
    let Risk::Ask {
        reason,
        kind,
        text,
        detail,
    } = &risks[top]
    else {
        return Risk::Free;
    };
    // That login details go out, and where to, is what the card says first.
    let text = risks
        .iter()
        .filter(|_| *reason != Money)
        .find_map(|risk| match risk {
            Risk::Ask { text, .. } if private::sends_logins(risk) => Some(text),
            _ => None,
        })
        .unwrap_or(text);
    let base_of = |detail: &Option<String>| {
        let detail = detail.as_deref()?;
        let base = detail.rsplit_once(PARTS_HEADING);
        let base = base.map_or(detail, |(base, _)| base);
        (!base.is_empty()).then(|| base.to_owned())
    };
    // A card about a replaced file knows only the file: what the command sends is with the others.
    let base = base_of(detail).or_else(|| {
        risks.iter().find_map(|risk| match risk {
            Risk::Ask { detail, .. } => base_of(detail),
            Risk::Free => None,
        })
    });
    // A GUI action and a replaced file keep the card from ever being waived by words or by an
    // earlier card.
    let overwrite = risks
        .iter()
        .any(|risk| matches!(risk, Risk::Ask { kind, .. } if kind.starts_with("mac_overwrite:")));
    let unclear = risks
        .iter()
        .any(|risk| matches!(risk, Risk::Ask { kind, .. } if kind.ends_with(":unklar")));
    // A way out that asks in every mode keeps saying so, whatever else the action does.
    let always = risks.iter().any(
        |risk| matches!(risk, Risk::Ask { kind, .. } if kind.starts_with(escape::ALWAYS_KIND)),
    );
    let kind = if always {
        let unclear = if unclear { ":unklar" } else { "" };
        format!("{}{}{unclear}", escape::ALWAYS_KIND, reason.as_str())
    } else if unclear {
        bash::UNCLEAR_KIND.to_string()
    } else if gui.is_some() && !kind.starts_with("mac_ui:") {
        format!("mac_ui:{}", reason.as_str())
    } else if overwrite && !kind.starts_with("mac_ui:") && !kind.starts_with("mac_overwrite:") {
        format!("mac_overwrite:{}", reason.as_str())
    } else {
        kind.clone()
    };
    // A real deletion beside a replaced file keeps the card also where replacing alone needs none.
    let deletes = risks.iter().any(|risk| {
        matches!(risk, Risk::Ask { kind, .. } if !kind.starts_with("mac_overwrite:"))
            && risk_reasons(risk).contains(&Delete)
    });
    let kind = match deletes && kind.starts_with("mac_overwrite:") && !kind.ends_with('+') {
        true => format!("{kind}+"),
        false => kind,
    };
    let mut merged = ask(*reason, kind, text, base, parts);
    if risks.iter().any(is_unsure) {
        merged = unsure(merged);
    }
    match risks.iter().any(cannot_keep) {
        true => old_content_is_lost(merged),
        false => merged,
    }
}

/// The last sentence of a card whose action replaces something that cannot be copied aside
/// first. It stays on the card whatever else is merged into it.
pub const NOT_KEPT: &str = "Die alte Fassung lässt sich nicht vorher sichern.";

/// On the card of an action whose targets or commands show only when it runs.
pub const UNSURE: &str = "Was es genau tut, zeigt sich erst beim Ausführen.";

/// Whether the reviewer looks at `risk` in "Auto" for that reason.
pub fn is_unsure(risk: &Risk) -> bool {
    matches!(risk, Risk::Ask { text, .. } if text.contains(UNSURE))
}

/// `risk` with `UNSURE` on its card, before `NOT_KEPT`.
pub fn unsure(risk: Risk) -> Risk {
    let lost = cannot_keep(&risk);
    match risk {
        Risk::Ask {
            reason,
            kind,
            text,
            detail,
        } if !text.contains(UNSURE) => {
            let marked = Risk::Ask {
                reason,
                kind,
                text: format!("{} {UNSURE}", text.trim_end_matches(NOT_KEPT).trim_end()),
                detail,
            };
            match lost {
                true => old_content_is_lost(marked),
                false => marked,
            }
        }
        other => other,
    }
}

/// Whether `risk` says that an old version is lost: it is a card in "Auto", and the user's yes to
/// it lets the command run without the copy.
pub fn cannot_keep(risk: &Risk) -> bool {
    matches!(risk, Risk::Ask { text, .. } if text.ends_with(NOT_KEPT))
}

/// `risk` with `NOT_KEPT` as the last sentence of its card.
pub fn old_content_is_lost(risk: Risk) -> Risk {
    match risk {
        Risk::Ask {
            reason,
            kind,
            text,
            detail,
        } if !text.ends_with(NOT_KEPT) => Risk::Ask {
            reason,
            kind,
            text: format!("{text} {NOT_KEPT}"),
            detail,
        },
        other => other,
    }
}

/// Whether `risk` is, or contains as a part, spending money. Money is decided by its own card
/// every time: no earlier allowed card, quote or rule covers it, whatever the top reason is.
pub fn has_money_part(risk: &Risk) -> bool {
    let Risk::Ask { reason, detail, .. } = risk else {
        return false;
    };
    *reason == RiskReason::Money
        || detail
            .as_deref()
            .and_then(|detail| detail.rsplit_once(PARTS_HEADING))
            .is_some_and(|(_, parts)| {
                parts
                    .lines()
                    .any(|line| line.starts_with(&format!("{}: ", RiskReason::Money.label_de())))
            })
}

/// A file whose content goes out, for the details of a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileText {
    /// As the command names it; empty when only running it tells.
    pub name: String,
    /// What stands in it, login details covered; `None` when nobody could read it safely.
    pub text: Option<String>,
}

/// `risk` with the content of `files` under its details. What is left out is said in a line that
/// starts at the margin; what a file holds is set in, so no file can write such a line itself.
pub fn show_files(risk: Risk, files: &[FileText]) -> Risk {
    /// Characters of one file, and of all of them.
    const ONE: usize = 6_000;
    const ALL: usize = 18_000;
    let parts = parts_of(&risk);
    let Risk::Ask {
        reason,
        kind,
        text,
        detail,
    } = &risk
    else {
        return risk;
    };
    if files.is_empty() {
        return risk;
    }
    // A rule of the user ("Vorher fragen bei …", "Immer erlauben") reads the card, never a file.
    let silent = reason.can_be_always_allowed();
    let base = detail.as_deref().unwrap_or_default();
    let base = base
        .rsplit_once(PARTS_HEADING)
        .map_or(base, |(base, _)| base);
    let mut shown = base.to_string();
    let mut left = ALL;
    for file in files {
        let name = show_hidden(&file.name.replace(['\n', '\r'], " "));
        let of = if name.is_empty() {
            "Inhalt aus einer Datei".to_string()
        } else {
            format!("Inhalt aus Datei {name}")
        };
        shown.push_str("\n\n");
        let text = file.text.as_deref().filter(|_| !silent && left > 0);
        let Some(text) = text else {
            shown.push_str(&format!("{of}, hier nicht gezeigt"));
            continue;
        };
        let (count, room) = (text.chars().count(), ONE.min(left));
        left -= room.min(count);
        let inside = if count <= room {
            shown.push_str(&format!("{of}:\n"));
            text.to_string()
        } else {
            let end = room / 3;
            let gone = count - room;
            shown.push_str(&format!(
                "{of} (gekürzt: In der Mitte fehlen {gone} Zeichen):\n"
            ));
            let start: String = text.chars().take(room - end).collect();
            let tail: String = text.chars().skip(count - end).collect();
            format!("{start}\n[…]\n{tail}")
        };
        let lines: Vec<String> = inside.lines().map(|line| format!("  {line}")).collect();
        shown.push_str(&lines.join("\n"));
    }
    ask(*reason, kind, text, Some(shown.trim_start().into()), parts)
}

const PARTS_HEADING: &str = "\n\nTeilaktionen:\n";

fn ask(
    reason: RiskReason,
    kind: impl Into<String>,
    text: impl AsRef<str>,
    detail: Option<String>,
    mut parts: Vec<ActionPart>,
) -> Risk {
    let has_targets = parts.iter().any(|part| !part.targets.is_empty());
    let has_heading = detail
        .as_ref()
        .is_some_and(|detail| detail.contains(PARTS_HEADING));
    let detail = if has_targets || parts.len() > 1 || has_heading {
        // The card is also the value passed to quote checking. Keep its full targets
        // here because the summary can be abbreviated and omit other actions.
        if parts.is_empty() {
            parts.push(ActionPart::new(reason, vec![]));
        }
        let mut detail = detail.unwrap_or_default();
        detail.push_str(PARTS_HEADING);
        let lines = parts.into_iter().map(|mut part| {
            for group in &mut part.targets {
                group.retain(|target| !connector::looks_like_secret(target));
            }
            format!("{}: {}", part.reason.label_de(), json!(part.targets))
        });
        detail.push_str(&lines.collect::<Vec<_>>().join("\n"));
        Some(detail)
    } else {
        detail
    };
    Risk::Ask {
        reason,
        kind: kind.into(),
        text: clip_card(text.as_ref()),
        detail,
    }
}

/// The line of a card, kept short. What it says about an old version that is lost and about what
/// shows only later stays whole: the server and "Auto" read it there (`cannot_keep`, `is_unsure`).
fn clip_card(text: &str) -> String {
    let mut line = text;
    let (mut lost, mut later) = (false, false);
    loop {
        if let Some(before) = line.strip_suffix(NOT_KEPT) {
            (line, lost) = (before.trim_end(), true);
        } else if let Some(before) = line.strip_suffix(UNSURE) {
            (line, later) = (before.trim_end(), true);
        } else {
            break;
        }
    }
    let mut line = clip(line, 120, 119, "…");
    for (says, mark) in [(later, UNSURE), (lost, NOT_KEPT)] {
        if says {
            line = format!("{line} {mark}").trim_start().to_string();
        }
    }
    line
}

fn clip(text: &str, max: usize, keep: usize, suffix: &str) -> String {
    let mut units = 0;
    let mut end = None;
    for (index, ch) in text.char_indices() {
        units += ch.len_utf16();
        if units > max {
            return format!("{}{suffix}", &text[..end.unwrap_or(index)]);
        }
        if units > keep && end.is_none() {
            end = Some(index);
        }
    }
    text.to_owned()
}

/// The shell command in a harness payload: `command` (text, or an argv list such as
/// `["bash", "-lc", "…"]`), `cmd` or Antigravity's `CommandLine`.
pub fn shell_command(input: &Value) -> Option<String> {
    let value = ["command", "cmd", "CommandLine"]
        .iter()
        .find_map(|key| input.get(*key))?;
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Array(argv) => {
            let argv: Vec<&str> = argv.iter().filter_map(Value::as_str).collect();
            match argv.as_slice() {
                [_, flag, script] if ["-c", "-lc"].contains(flag) => Some((*script).into()),
                _ if !argv.is_empty() => Some(argv.join(" ")),
                _ => None,
            }
        }
        _ => None,
    }
}

/// `input` without the announcement for the live line before its command ([`talk::after_announcement`]):
/// everything that judges the command, shows it on a card or compares it with a rule sees it alone.
pub fn without_announcement(input: &Value, botctl: &str) -> Value {
    let mut input = input.clone();
    for key in ["command", "cmd", "CommandLine"] {
        let Some(value) = input.get_mut(key) else {
            continue;
        };
        // `["bash", "-lc", script]` or the script itself.
        let script = match value {
            Value::Array(argv) if argv.len() == 3 => argv.last_mut(),
            Value::String(_) => Some(value),
            _ => None,
        };
        if let Some(script) = script
            && let Some(alone) = script
                .as_str()
                .and_then(|command| talk::after_announcement(command, botctl))
                .map(String::from)
        {
            *script = Value::String(alone);
        }
        break;
    }
    input
}

/// The file a file tool reads or writes.
fn file_path(input: &Value) -> Option<&str> {
    [
        "file_path",
        "path",
        "notebook_path",
        "target_file",
        "TargetFile",
        "AbsolutePath",
    ]
    .iter()
    .find_map(|key| input[*key].as_str())
}

const SYSTEM_DIRS: [&str; 9] = [
    "/etc/",
    "/usr/",
    "/bin/",
    "/sbin/",
    "/lib/",
    "/lib64/",
    "/boot/",
    "/Library/",
    "/System/",
];
const SHELL_FILES: [&str; 8] = [
    "/.bashrc",
    "/.bash_profile",
    "/.zshrc",
    "/.profile",
    "/.config/systemd/",
    "/LaunchAgents/",
    "/LaunchDaemons/",
    "/.ssh/",
];

/// File tools: reading or writing credentials asks (`geheimnis`); writing system or
/// login-shell files asks (`system`). Ordinary workspace files stay free.
pub fn classify_file(path: &str, write: bool) -> Risk {
    let path = path.trim();
    let credentials = bash::uses_secrets(path)
        || path.ends_with("/auth.json")
        || path.ends_with(".credentials.json")
        || path.contains("/.aws/");
    // Reading credentials is classified too: it makes no card by default, but a "geheimnis"
    // rule of the user (Erst fragen) must still find it.
    let (reason, verb) = if credentials {
        (
            Credentials,
            if write {
                "Ändert Zugangsdaten"
            } else {
                "Liest Zugangsdaten"
            },
        )
    } else if write
        && (SYSTEM_DIRS.iter().any(|dir| path.starts_with(dir))
            || SHELL_FILES.iter().any(|file| path.contains(file)))
    {
        (System, "Ändert Systemdatei")
    } else {
        return Risk::Free;
    };
    ask(
        reason,
        format!("file:{}", reason.as_str()),
        format!("{verb}: {path}"),
        None,
        vec![ActionPart::new(reason, vec![vec![path.into()]])],
    )
}

/// The files a Codex `apply_patch` touches, also the new name of a moved one.
fn patched_files(patch: &str) -> impl Iterator<Item = &str> {
    patch.lines().filter_map(|line| {
        [
            "*** Update File: ",
            "*** Add File: ",
            "*** Delete File: ",
            "*** Move to: ",
        ]
        .iter()
        .find_map(|head| line.strip_prefix(head))
        .map(str::trim)
    })
}

/// The patch of a Codex `apply_patch` call. The hook hands it over as `command` (*measured* with 0.180.0).
fn patch_of(input: &Value) -> Option<&str> {
    ["command", "patch", "input"]
        .iter()
        .find_map(|key| input[*key].as_str())
}

/// What a Codex `apply_patch` puts into files: the file (a moved one under its new name), the new
/// lines, and whether they come to what it already holds. Empty for every other tool.
pub fn patched_texts(tool: &str, input: &Value) -> Vec<(String, String, bool)> {
    let mut files: Vec<(String, String, bool)> = Vec::new();
    for line in patch_of(input)
        .filter(|_| tool == "apply_patch")
        .unwrap_or_default()
        .lines()
    {
        if let Some(path) = line.strip_prefix("*** Add File: ") {
            files.push((path.trim().into(), String::new(), false));
        } else if let Some(path) = line.strip_prefix("*** Update File: ") {
            files.push((path.trim().into(), String::new(), true));
        } else if let Some((file, text, _)) = files.last_mut() {
            if let Some(path) = line.strip_prefix("*** Move to: ") {
                *file = path.trim().into();
            } else if let Some(new) = line.strip_prefix('+') {
                text.push_str(new);
                text.push('\n');
            }
        }
    }
    files
}

/// The files a file tool writes. Empty for every other tool.
fn written_paths(tool: &str, input: &Value) -> Vec<String> {
    if tool == "apply_patch" {
        return patch_of(input).map_or_else(Vec::new, |patch| {
            patched_files(patch).map(str::to_string).collect()
        });
    }
    match WRITERS.contains(&tool) {
        true => file_path(input).map(str::to_string).into_iter().collect(),
        false => Vec::new(),
    }
}

/// What a file tool of any program puts into files: the file, the text, and whether it comes to what
/// the file already holds (an edit). Empty for every other tool.
pub fn tool_texts(tool: &str, input: &Value) -> Vec<(String, String, bool)> {
    let Some(path) = file_path(input).filter(|_| WRITERS.contains(&tool)) else {
        return patched_texts(tool, input);
    };
    let text = |of: &Value, keys: &[&str]| {
        keys.iter()
            .find_map(|key| of[*key].as_str())
            .map(str::to_string)
    };
    let mut texts = Vec::new();
    if let Some(whole) = text(input, &["content", "contents", "CodeContent"]) {
        texts.push((path.to_string(), whole, false));
    }
    let several = ["edits", "ReplacementChunks"]
        .into_iter()
        .filter_map(|key| input[key].as_array())
        .flatten();
    for edit in several.chain([input]) {
        if let Some(new) = text(edit, &["new_string", "new_source", "ReplacementContent"]) {
            texts.push((path.to_string(), new, true));
        }
    }
    texts
}

/// The tools of the programs that write a file.
const WRITERS: [&str; 13] = [
    "Write",
    "Edit",
    "MultiEdit",
    "NotebookEdit",
    "write",
    "edit",
    "write_file",
    "edit_file",
    "create_file",
    "replace",
    "write_to_file",
    "replace_file_content",
    "multi_replace_file_content",
];

/// Codex `apply_patch`: every file it touches, and what it deletes like `rm` at the same place. A file
/// the same patch adds again is replaced, not deleted.
fn classify_patch(patch: &str, place: bash::Place) -> Risk {
    let added = |path: &str| {
        patch
            .lines()
            .any(|line| line.strip_prefix("*** Add File: ").map(str::trim) == Some(path))
    };
    let deleted = patch
        .lines()
        .filter_map(|line| line.strip_prefix("*** Delete File: "))
        .map(str::trim)
        .filter(|path| !added(path) && !place.may_delete(path))
        .map(|path| {
            ask(
                Delete,
                "patch:loeschen",
                format!("Löscht endgültig: {path}"),
                None,
                vec![ActionPart::new(Delete, vec![bash::path_target(path)])],
            )
        });
    merge(
        patched_files(patch)
            .map(|path| classify_file(path, true))
            .chain(deleted),
    )
}

/// The card for a command that could not be classified in time, or was too long or too deep:
/// it asks like a deletion, and only the command itself names it.
pub fn unclear_card(command: &str) -> Risk {
    bash::unclear(command)
}

pub fn classify_tool(tool: &str, input: &Value) -> Risk {
    classify_tool_at(tool, input, bash::Place::Shared)
}

/// The same for an Orbi in its own Docker container: deleting its own files never asks.
pub fn classify_tool_in_container(tool: &str, input: &Value) -> Risk {
    classify_tool_at(tool, input, bash::Place::Own)
}

/// Whether a forced push is why the command asks.
pub fn forced_push(input: &Value) -> bool {
    shell_command(input).is_some_and(|command| {
        let without = json!({ "command": command.replace("push", "status") });
        command.contains("push") && classify_tool_in_container("Bash", &without) == Risk::Free
    })
}

/// A forced push that could stay inside the Orbi's own container: the folders whose remotes the
/// server has to look at (all of them must be paths in the container). None: it asks as always.
pub fn own_push_folders(input: &Value, cwd: &str) -> Option<Vec<String>> {
    let command = shell_command(input)?;
    // `pushd` and the options that name another repository lead out of these folders too.
    const OUT: [&str; 13] = [
        ":",
        "@",
        "remote",
        "config",
        "GIT_",
        "gh ",
        "$",
        "`",
        "pushd",
        "popd",
        "--git-dir",
        "--work-tree",
        "--chdir",
    ];
    if !command.contains("push") || OUT.iter().any(|part| command.contains(part)) {
        return None;
    }
    // Nothing else in the command may need a card.
    let without = json!({ "command": command.replace("push", "status") });
    if classify_tool_in_container("Bash", &without) != Risk::Free {
        return None;
    }
    let mut folders = vec![cwd.to_string()];
    for part in bash::segments(&command) {
        let words = bash::tokenize(&part);
        for (index, word) in words.iter().enumerate() {
            // A script in quotes (`bash -c 'cd /x && git push -f'`) goes where it wants.
            if word.contains("push") && (word.contains("cd ") || word.contains("-C ")) {
                return None;
            }
            if word != "cd" && word != "-C" {
                continue;
            }
            // `cd`, `cd ~/x`, `cd -` and `cd -- x`: a folder the text does not tell.
            let folder = words.get(index + 1)?;
            if folder.starts_with(['~', '-']) {
                return None;
            }
            folders.push(if folder.starts_with('/') {
                folder.clone()
            } else {
                format!("{}/{folder}", folders.last()?)
            });
        }
    }
    Some(folders)
}

/// Whether the shell would eat part of a message: in double quotes it runs `` `code` `` and turns
/// `$50` into "0" and the sign behind an amount, as in `**100 $**`, into nothing. Only for the `botctl` commands that send text or type it on the Mac; a quoted
/// heredoc is safe.
pub fn shell_eats_text(input: &Value) -> bool {
    let Some(command) = shell_command(input) else {
        return false;
    };
    let sends = [
        "say",
        "ask",
        "draft",
        "send",
        "question",
        "approve",
        "show",
        "task now",
        "mac steps",
        "mac operate",
    ]
    .iter()
    .any(|verb| command.contains(&format!("botctl {verb} ")));
    if !sends || command.contains("<<'") || command.contains("<<\"") {
        return false;
    }
    let mut quote = None;
    let mut chars = command.chars().peekable();
    // Whether an amount stands right before: then a `$` is money, not a variable.
    let mut amount = false;
    while let Some(ch) = chars.next() {
        let after_amount = amount;
        amount = ch.is_ascii_digit() || amount && " \u{a0}\u{202f}*_".contains(ch);
        match (quote, ch) {
            (None | Some('"'), '\\') => {
                chars.next();
            }
            (Some('"'), '`') => return true,
            (Some('"'), '$') if chars.peek().is_some_and(char::is_ascii_digit) => return true,
            (Some('"'), '$')
                if after_amount && chars.peek().is_some_and(|next| "*@#?!-$".contains(*next)) =>
            {
                return true;
            }
            (None, '"' | '\'') => quote = Some(ch),
            (Some(open), _) if open == ch => quote = None,
            _ => {}
        }
    }
    false
}

/// The Orbi's reason for a deletion in plain words: a line `# warum: …` in the shell command.
pub fn shell_why(input: &Value) -> Option<String> {
    let command = shell_command(input)?;
    command.lines().find_map(|line| {
        let line = line.trim();
        let why = line
            .strip_prefix("# warum:")
            .or_else(|| line.strip_prefix("# why:"))?
            .trim();
        (why.chars().count() >= 10).then(|| why.chars().take(300).collect())
    })
}

fn classify_tool_at(tool: &str, input: &Value, place: bash::Place) -> Risk {
    let string = |key: &str| input[key].as_str();
    match tool {
        // `Monitor` of Claude Code runs a shell command in the background.
        "Bash" | "bash" | "shell" | "local_shell" | "exec_command" | "run_command"
        | "run_terminal_cmd" | "Monitor" => shell_command(input).map_or(Risk::Free, |c| {
            // Too long to be read: it asks.
            if c.len() > bash::MAX_INPUT {
                return bash::unclear(&c);
            }
            let given = c;
            let c = bash::resolve_names(&given);
            // The server judges a lone `botctl mac …` call and every `botctl screen key|type`
            // itself; asking here too would show two cards for one action.
            if macrun::single_botctl_mac(&c) {
                Risk::Free
            } else {
                let risks = [
                    macrun::critical_shell(&c, place),
                    private::logins_leave(&given),
                ];
                let risk = spelling::with_plain(merge(risks), &given, |text| {
                    merge([
                        macrun::critical_shell(text, place),
                        private::logins_leave(text),
                    ])
                });
                bash::show_command(risk, &given)
            }
        }),
        tool if WRITERS.contains(&tool) => {
            file_path(input).map_or(Risk::Free, |p| classify_file(p, true))
        }
        "Read" | "read" | "read_file" | "view_file" | "NotebookRead" => {
            file_path(input).map_or(Risk::Free, |p| classify_file(p, false))
        }
        "apply_patch" => patch_of(input).map_or(Risk::Free, |patch| classify_patch(patch, place)),
        "mac_shell" => string("command").map_or(Risk::Free, |command| {
            bash::show_command(mac::classify_shell(command), command)
        }),
        "mac_applescript" => string("script").map_or(Risk::Free, |script| {
            bash::show_command(mac::classify_applescript(script), script)
        }),
        "mac_shortcut" => string("name").map_or(Risk::Free, mac::classify_shortcut),
        "orbitbot_approve" | "confirm_action" => {
            let reason = string("reason")
                .and_then(RiskReason::parse)
                .unwrap_or(Message);
            let summary = string("summary").unwrap_or_default().trim();
            let text = if summary.is_empty() {
                reason.label_de()
            } else {
                summary
            };
            ask(
                reason,
                format!("desktop:{}", reason.as_str()),
                text,
                None,
                vec![],
            )
        }
        "create_orbi" => {
            let name = string("name").unwrap_or_default().trim();
            let job = string("job").unwrap_or_default().trim();
            let title = if name.is_empty() { "?" } else { name };
            ask(
                Permanent,
                tool,
                format!("Legt Orbi „{title}“ an"),
                Some(format!(
                    "Name: {name}\nAufgabe: {job}\nDazu wird eine Sandbox erstellt."
                )),
                vec![ActionPart::new(Permanent, vec![vec![name.into()]])],
            )
        }
        "apple_calendar_invite" => {
            let title = string("eventTitle").unwrap_or("?");
            let calendar = string("calendar").unwrap_or("?");
            let scope = if input["series"] == true {
                "gesamte Terminserie"
            } else {
                "einzelner Termin"
            };
            let attendees = input["attendees"]
                .as_array()
                .filter(|values| !values.is_empty());
            let (attendees, notice) = attendees.map_or_else(
                || ("keine".into(), ""),
                |values| {
                    (
                        values.iter().map(js_string).collect::<Vec<_>>().join("; "),
                        "\nBestehende Teilnehmer können eine Benachrichtigung erhalten.",
                    )
                },
            );
            let stringify = |key: &str| {
                if input[key].is_null() {
                    "?".into()
                } else {
                    js_string(&input[key])
                }
            };
            let start = stringify("eventStart");
            let recipient = stringify("recipient");
            ask(
                Message,
                tool,
                format!("Lädt ein zu Termin „{title}“ in „{calendar}“"),
                Some(format!(
                    "Kalender: {calendar}\nTermin: {title}\nBisheriger Beginn: {start}\nUmfang: {scope}\nBisherige Teilnehmer: {attendees}{notice}\nEmpfänger: {recipient}"
                )),
                vec![],
            )
        }
        _ => {
            let connector = tool
                .strip_prefix("mcp__")
                .and_then(|name| name.split_once("__"))
                .or_else(|| {
                    tool.strip_prefix("connector:")
                        .and_then(|name| name.split_once(':'))
                });
            match connector {
                Some((server, name)) if !server.is_empty() && !name.is_empty() => {
                    connector::classify_call(tool, server, name, input)
                }
                _ => Risk::Free,
            }
        }
    }
}

fn js_string(value: &Value) -> String {
    match value {
        Value::String(value) => value.clone(),
        Value::Number(number) => number
            .as_f64()
            .map_or_else(|| number.to_string(), number_string),
        Value::Object(_) => "[object Object]".into(),
        Value::Array(values) => values
            .iter()
            .map(|value| {
                if value.is_null() {
                    String::new()
                } else {
                    js_string(value)
                }
            })
            .collect::<Vec<_>>()
            .join(","),
        _ => value.to_string(),
    }
}

fn number_string(number: f64) -> String {
    if number == 0.0 {
        "0".into()
    } else if !(1e-6..1e21).contains(&number.abs()) {
        let scientific = format!("{number:e}");
        scientific.replace("e", if number.abs() >= 1e21 { "e+" } else { "e" })
    } else {
        number.to_string()
    }
}

/// A message from a draft. Every address, cc and bcc included, is a target the user's message
/// must name; a copy they never saw is never covered.
pub fn outbound(
    channel: &str,
    recipients: &[String],
    cc: &[String],
    bcc: &[String],
    body: &str,
) -> Risk {
    let mut detail = format!("Empfänger: {}", recipients.join(", "));
    for (label, list) in [("CC", cc), ("BCC", bcc)] {
        if !list.is_empty() {
            detail.push_str(&format!("\n{label}: {}", list.join(", ")));
        }
    }
    let targets = recipients
        .iter()
        .chain(cc)
        .chain(bcc)
        .map(|address| vec![address.clone()])
        .collect();
    ask(
        Message,
        format!("outbound:{channel}"),
        format!("Sendet über {channel}: {body}"),
        Some(detail),
        vec![ActionPart::new(Message, targets)],
    )
}

pub fn user_said_covers(quote: &str, last_user_message: &str, risk: &Risk) -> bool {
    user_said_covers_listed(quote, last_user_message, "", risk)
}

/// Whether the user's request is for the private data `risk` reads (`private::said_store`).
pub fn user_asked_for_private(request: &str, risk: &Risk) -> bool {
    let parts = parts_of(risk);
    // Who wants to see something does not want it sent somewhere.
    if parts.iter().any(|part| part.reason == Message) {
        return false;
    }
    let stores: Vec<String> = parts
        .into_iter()
        .filter(|part| part.reason == Private)
        .flat_map(|part| part.targets.into_iter().flatten())
        .collect();
    !stores.is_empty()
        && stores
            .iter()
            .all(|store| private::said_store(request, store))
}

/// Like `user_said_covers`, but a full path also counts as named when the Orbi's reply right
/// before the user's message (`listed`) names it: "lösche alles aus 1" after a list of paths.
/// `listed` is the Orbi's own bubble only, never a handoff text or its `say --here` sentence
/// about another Orbi's job (the server's `reply_before` skips those, ADR 23).
/// shortcut: the whole reply counts, not only the item the user picked ("1"); narrow it if
/// Orbis start listing paths they were not asked to remove.
pub fn user_said_covers_listed(
    quote: &str,
    last_user_message: &str,
    listed: &str,
    risk: &Risk,
) -> bool {
    let Risk::Ask { reason, detail, .. } = risk else {
        return false;
    };
    let said = normalize_said(&said::own_lines(quote));
    if said.encode_utf16().count() < 8 || !said.contains(' ') {
        return false;
    }
    let text = normalize_said(&said::own_lines(last_user_message));
    let Some(at) = text.find(&said) else {
        return false;
    };
    // "Nicht löschen", "don't delete": a negation only counts when the same clause has the verb.
    if clause_negates(&text, at, said.len()) {
        return false;
    }
    let Some((_, parts)) = detail
        .as_deref()
        .and_then(|detail| detail.rsplit_once(PARTS_HEADING))
    else {
        return said_reason(&said, *reason)
            && (!needs_order(*reason) || ordered(last_user_message, *reason).any());
    };
    let own = said::Said::new(&text, at..at + said.len());
    let listed = if own.takes_the_whole_list() {
        home_paths(listed)
    } else {
        String::new()
    };
    let mut lines = parts.lines().peekable();
    if !lines
        .peek()
        .is_some_and(|line| line.starts_with(reason.label_de()))
    {
        return false;
    }
    let mut orders: Vec<(RiskReason, order::Orders)> = Vec::new();
    lines.all(|line| {
        let Some((label, targets)) = line.split_once(": ") else {
            return false;
        };
        let Some(reason) = RiskReason::ALL
            .into_iter()
            .find(|reason| reason.label_de() == label)
        else {
            return false;
        };
        let Ok(targets) = serde_json::from_str::<Vec<Vec<String>>>(targets) else {
            return false;
        };
        // The data itself is what the user has to have asked for, not the command that reads it.
        if reason == Private {
            return targets
                .iter()
                .flatten()
                // The folder counts from the whole message, also when the quote leaves it out.
                .all(|store| {
                    private::said_store(&said, store)
                        && (!store.contains('@') || private::said_store(&text, store))
                });
        }
        // A word for the action and the name of its target are not enough: "Kann ich ~/x löschen?"
        // has both and orders nothing.
        if needs_order(reason) && !orders.iter().any(|(of, _)| *of == reason) {
            orders.push((reason, ordered(last_user_message, reason)));
        }
        let orders = orders.iter().find(|(of, _)| *of == reason);
        let orders = orders.map(|(_, orders)| orders);
        said_reason(&said, reason)
            && orders.is_none_or(order::Orders::any)
            && targets.iter().all(|group| {
                own.names(group, reason, orders)
                    || group.iter().any(|target| names_path(&listed, target))
            })
    })
}

/// What the user's words only cover when a sentence orders it.
fn needs_order(reason: RiskReason) -> bool {
    matches!(reason, Message | Delete | Publish)
}

fn ordered(message: &str, reason: RiskReason) -> order::Orders {
    // "Schreib a@b und zeig sie mir, bevor du sie abschickst" orders no mail yet.
    let own = match wants_to_be_asked(message) {
        true => String::new(),
        false => said::own_lines(message).to_string(),
    };
    order::Orders::new(&own, reason)
}

/// The text, normalized like a quote, with the home folder (`/Users/name/`, `/home/name/`,
/// `$HOME/`) as `~/`. A folder called `Users` on another disk is none.
fn home_paths(text: &str) -> String {
    let mut text = normalize_said(text)
        .replace("${home}/", "~/")
        .replace("$home/", "~/");
    for homes in ["/users/", "/home/"] {
        let mut from = 0;
        while let Some(at) = text[from..].find(homes).map(|at| at + from) {
            let name = &text[at + homes.len()..];
            match name.find('/') {
                Some(end)
                    if end > 0 && !name[..end].contains(' ') && !goes_on(&text[..at], homes) =>
                {
                    text.replace_range(at..at + homes.len() + end + 1, "~/");
                    from = at + 2;
                }
                _ => from = at + homes.len(),
            }
        }
    }
    text
}

/// Whether `path` is only the rest of a longer path that `before` starts: `/Users/anna` in
/// `/Volumes/Backup/Users/anna`, `docs/a` in `mydocs/a`.
fn goes_on(before: &str, path: &str) -> bool {
    before.ends_with(|ch: char| {
        ch.is_alphanumeric()
            || matches!(ch, '_' | '-' | '.')
            || matches!(ch, '~' | '/') && path.starts_with(['/', '~'])
    })
}

/// Whether `text` names exactly this path (not only a folder inside it). Only full paths with
/// a real last part count; a bare name, `~/`, `/` or a wildcard never does.
fn names_path(text: &str, target: &str) -> bool {
    let path = home_paths(target);
    let path = path.trim_end_matches('/');
    let last = path.rsplit('/').next().unwrap_or_default();
    if !path.contains('/') || ["", "~", ".", ".."].contains(&last) || path.contains(['*', '?']) {
        return false;
    }
    text.match_indices(path).any(|(at, _)| {
        if goes_on(&text[..at], path) {
            return false;
        }
        let rest = &text[at + path.len()..];
        let rest = rest.strip_prefix(['/', '.', ',', '!', '?']).unwrap_or(rest);
        rest.chars()
            .next()
            .is_none_or(|ch| ch.is_whitespace() || ")]}>|;:`".contains(ch))
    })
}

/// Whether the clause around the quote (up to the next `.`, `!`, `?`, `;`, `,` or line break) holds
/// both a negation and the verb of the action ("lösch das nicht", "don't delete"). A "nicht"
/// elsewhere in the message negates nothing here.
fn clause_negates(text: &str, at: usize, len: usize) -> bool {
    // A dot ends a clause only at the end of a sentence (`a.txt` is one word).
    let breaks = |index: usize, ch: char| {
        matches!(ch, '!' | '?' | ';' | ',' | '\n')
            || ch == '.'
                && text[index + 1..]
                    .chars()
                    .next()
                    .is_none_or(char::is_whitespace)
    };
    let start = text[..at]
        .char_indices()
        .rev()
        .find(|(index, ch)| breaks(*index, *ch))
        .map_or(0, |(index, ch)| index + ch.len_utf8());
    let end = text[at + len..]
        .char_indices()
        .find(|(index, ch)| breaks(at + len + *index, *ch))
        .map_or(text.len(), |(index, _)| at + len + index);
    let mut clause_start = start;
    let mut clauses = Vec::new();
    for (index, ch) in text[start..end].char_indices() {
        if breaks(start + index, ch) {
            clauses.push(&text[clause_start..start + index]);
            clause_start = start + index + ch.len_utf8();
        }
    }
    clauses.push(&text[clause_start..end]);
    clauses.into_iter().any(|clause| {
        negated(clause)
            && ([DELETE_WORDS, PUBLISH_WORDS, MESSAGE_WORDS]
                .iter()
                .flat_map(|words| words.iter())
                .any(|word| names_word(clause, word))
                || has_word(clause, "rm"))
    })
}

fn normalize_said(value: &str) -> String {
    value
        .to_lowercase()
        .replace(['„', '“', '”', '"', '\'', '«', '»', '‚', '‘', '’'], "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn negated(said: &str) -> bool {
    let letter = |ch: char| ch.is_ascii_lowercase() || "äöüß".contains(ch);
    [
        "nicht", "nie", "niemals", "kein", "keine", "keinen", "keinem", "keiner", "nichts", "nix",
        "stopp", "stop", "dont", "do not", "never", "not",
    ]
    .iter()
    .any(|word| {
        said.match_indices(word).any(|(at, word)| {
            !said[..at].ends_with(letter) && !said[at + word.len()..].starts_with(letter)
        })
    })
}

const PUBLISH_WORDS: &[&str] = &[
    "veröffentlich",
    "veroeffentlich",
    "post",
    "publish",
    "tweet",
    "deploy",
    "release",
    "hochlad",
    "online",
];
const MESSAGE_WORDS: &[&str] = &[
    "schick",
    "send",
    "mail",
    "nachricht",
    "antwort",
    "kommentar",
    "kommentier",
    "einlad",
    "reply",
    "message",
    "benachrichtig",
    "schreib",
];
/// Stems of the verbs for deleting, with the endings of `INFLECTIONS` ("gelöscht", "löschen",
/// "deleted", "removing", "wiped", "erased").
const DELETE_WORDS: &[&str] = &[
    "lösch",
    "loesch",
    "losch",
    "gelösch",
    "geloesch",
    "weglösch",
    "wegloesch",
    "entfern",
    "delet",
    "remov",
    "vernicht",
    "leer",
    "wip",
    "eras",
    // What a command that deletes without a path is called.
    "unpublish",
    "force",
    "destroy",
    "drop",
    "purge",
    "prune",
    "terminat",
    "uninstall",
    "truncat",
];

fn said_reason(said: &str, reason: RiskReason) -> bool {
    // Money is never waived by the user's words (step 7, ADR 29, overrides an earlier rule
    // of 2026-11-29): a purchase always gets its own card, whatever the
    // user wrote. The old word list is gone on purpose.
    let words: &[&str] = match reason {
        Money => return false,
        // Judged per store (`private::said_store`), never by one word list.
        Private => return false,
        Calendar => return private::said_store(said, "calendar"),
        Publish => PUBLISH_WORDS,
        Message => MESSAGE_WORDS,
        Delete => DELETE_WORDS,
        Credentials => &[
            "secret",
            "token",
            "key",
            "schlüssel",
            "passwort",
            "password",
            "zugang",
            ".env",
            "credential",
        ],
        System => &[
            "sudo",
            "install",
            "system",
            "einstell",
            "dienst",
            "autostart",
            "cron",
            "launchctl",
            "systemctl",
        ],
        Permanent => &[
            "schreib",
            "notiz",
            "speicher",
            "anleg",
            "erstell",
            "skill",
            "fähigkeit",
            "regel",
            "merk",
            "ergänz",
            "anhäng",
            "notier",
            "write",
            "create",
            "append",
            "save",
        ],
    };
    // The reasons that ask are matched by whole words ("Postfach" is no "post"); the others make
    // no card by default, so their old, loose match only matters after an "Erst fragen" rule.
    let strict = reason.asks_by_default();
    // "Lade x nach … hoch" sends it there, like "schick x an …".
    reason == Message && uploads(said)
        || words.iter().any(|word| {
            if strict {
                names_word(said, word)
            } else {
                said.contains(word)
            }
        })
        || reason == Delete && has_word(said, "rm")
        || reason == Message
            && said
                .match_indices("dm")
                .any(|(at, _)| !said[at + 2..].starts_with(ascii_word))
}

/// "lade … hoch", "hochladen", "upload". Where to and what stays the business of the targets.
fn uploads(said: &str) -> bool {
    // An address may hold the word (`…/upload`): it says nothing about what to do.
    let said: Vec<&str> = said.split(' ').filter(|word| !word.contains('/')).collect();
    // "upload" is also the noun ("der letzte Upload"): it asks only where a request starts.
    let asks = said.iter().enumerate().any(|(at, word)| {
        let before = at.checked_sub(1).map(|at| said[at]).unwrap_or(".");
        word.trim_end_matches(['.', ',', '!', '?', ':']) == "upload"
            && (before.ends_with(['.', ',', '!', '?', ':'])
                || [
                    "bitte", "please", "und", "and", "dann", "then", "you", "mal", "jetzt", "now",
                ]
                .contains(&before))
    });
    let said = said.join(" ");
    asks || ["hochlad", "hochzulad"]
        .iter()
        .any(|word| names_word(&said, word))
        || (has_word(&said, "lade") || has_word(&said, "lad")) && has_word(&said, "hoch")
}

/// The endings a word may carry after the stem of a keyword: "lösch" is "löschen" and "lösche",
/// but "entfern" is not "Entfernung", "post" is not "Postfach" and "leer" is not "Leerzeichen".
const INFLECTIONS: &[&str] = &[
    "", "e", "en", "n", "t", "st", "te", "ten", "et", "est", "s", "es", "d", "ed", "ing", "ier",
    "iere", "ieren", "iert",
];

/// Whether `said` has a word that is `keyword` or the keyword with an ending (whole words only,
/// never a part of a longer word).
fn names_word(said: &str, keyword: &str) -> bool {
    said.match_indices(keyword).any(|(at, _)| {
        if said[..at].chars().next_back().is_some_and(char::is_alphanumeric) {
            return false;
        }
        let tail = &said[at + keyword.len()..];
        let end = tail
            .find(|ch: char| !ch.is_alphanumeric())
            .unwrap_or(tail.len());
        let ending = &tail[..end];
        // Keywords that are no word of their own (".env") end where they end.
        !keyword.ends_with(char::is_alphanumeric)
            || INFLECTIONS.contains(&ending)
            // "Einstellungen", "Installation": the system words take their noun endings too.
            || ["einstell", "install"].contains(&keyword) && ["ung", "ungen", "ation"].contains(&ending)
    })
}

fn contains_any(text: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| text.contains(needle))
}

fn ascii_word(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn has_word(text: &str, word: &str) -> bool {
    word_tails(text, word).any(|after| !after.starts_with(ascii_word))
}

fn word_tails<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = &'a str> {
    text.match_indices(word)
        .filter(|&(at, _)| !text[..at].ends_with(ascii_word))
        .map(move |(at, _)| &text[at + word.len()..])
}
