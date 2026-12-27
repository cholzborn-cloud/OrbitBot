//! The icon in the menu bar: the figure of the main Orbi as a template image (macOS colors it itself) and a
//! menu with what one wants from there. What it shows comes from the server through the tunnel, asked
//! again and again; the page takes no part.

use crate::files;
use crate::lang::t;
use serde_json::Value;
use std::sync::Mutex;
use tauri::AppHandle;
use tauri::image::Image;
use tauri::menu::{Menu, MenuBuilder, MenuItemBuilder};

pub const ID: &str = "tray";
/// Before the id of an Orbi in the id of its menu entry.
pub const ORBI: &str = "tray-orbi:";
const RECENT: usize = 4;

/// The figures drawn into `icons/tray` (`make-tray-icons.mjs`); the first one for anything else.
const FIGURES: [(&str, &[u8]); 15] = [
    ("strobi", include_bytes!("../icons/tray/strobi.png")),
    ("freddy", include_bytes!("../icons/tray/freddy.png")),
    ("citrus", include_bytes!("../icons/tray/citrus.png")),
    ("nova", include_bytes!("../icons/tray/nova.png")),
    ("rundi", include_bytes!("../icons/tray/rundi.png")),
    ("sunee", include_bytes!("../icons/tray/sunee.png")),
    ("kirby", include_bytes!("../icons/tray/kirby.png")),
    ("cloudee", include_bytes!("../icons/tray/cloudee.png")),
    ("cubee", include_bytes!("../icons/tray/cubee.png")),
    ("onee", include_bytes!("../icons/tray/onee.png")),
    ("rauti", include_bytes!("../icons/tray/rauti.png")),
    ("trixi", include_bytes!("../icons/tray/trixi.png")),
    ("tropi", include_bytes!("../icons/tray/tropi.png")),
    ("mopsi", include_bytes!("../icons/tray/mopsi.png")),
    ("dosi", include_bytes!("../icons/tray/dosi.png")),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Orbi {
    pub id: String,
    pub name: String,
}

/// What the menu shows. Empty without a connection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub main: Option<Orbi>,
    /// The figure of the main Orbi.
    pub figure: String,
    /// The Orbis that wrote last, without the main one.
    pub recent: Vec<Orbi>,
    pub approvals: usize,
    /// Whose chat holds the oldest open approval.
    pub approval_of: Option<String>,
}

static NOW: Mutex<Option<Snapshot>> = Mutex::new(None);

pub fn current() -> Snapshot {
    NOW.lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_default()
}

/// The chat that shows a card. A server before 0.5.15 only names the Orbi.
fn chat_of(card: &Value) -> Option<String> {
    let (kind, id) = match card["chatType"].as_str() {
        Some("group") => ("group", &card["chatId"]),
        Some(_) => ("bot", &card["chatId"]),
        None => ("bot", &card["botId"]),
    };
    id_of(id).map(|id| format!("{kind}:{id}"))
}

fn id_of(value: &Value) -> Option<String> {
    let id = value.as_str()?;
    // It goes into a menu id and into a script for the page.
    (!id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')))
    .then(|| id.to_string())
}

/// From `GET /api/bots` and `GET /api/approvals`.
pub fn read(bots: &Value, approvals: &Value) -> Snapshot {
    let mut list: Vec<(bool, i64, Orbi, String)> = bots
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|bot| {
            let orbi = Orbi {
                id: id_of(&bot["id"])?,
                name: crate::clip(bot["name"].as_str()?, 40),
            };
            Some((
                bot["primary"].as_bool().unwrap_or(false),
                bot["lastMessageAt"].as_i64().unwrap_or(0),
                orbi,
                bot["figure"].as_str().unwrap_or_default().into(),
            ))
        })
        .collect();
    list.sort_by_key(|(_, last, _, _)| std::cmp::Reverse(*last));
    let main = list.iter().find(|(primary, ..)| *primary);
    let pending = approvals.as_array().map_or(&[][..], Vec::as_slice);
    Snapshot {
        main: main.map(|(_, _, orbi, _)| orbi.clone()),
        figure: main.map(|(.., figure)| figure.clone()).unwrap_or_default(),
        recent: list
            .iter()
            .filter(|(primary, last, ..)| !primary && *last > 0)
            .take(RECENT)
            .map(|(_, _, orbi, _)| orbi.clone())
            .collect(),
        approvals: pending.len(),
        approval_of: pending.first().and_then(chat_of),
    }
}

/// Without a connection the menu is bare, but the figure stays.
pub fn offline(figure: &str) -> Snapshot {
    Snapshot {
        figure: figure.into(),
        ..Snapshot::default()
    }
}

/// Asks the server; `None` if it did not answer, then the last picture stays.
pub fn ask(port: u16, login: Option<&str>) -> Option<Snapshot> {
    let get = |path| files::get_json(port, path, login).ok();
    Some(read(&get("/api/bots")?, &get("/api/approvals")?))
}

fn png(figure: &str) -> &'static [u8] {
    FIGURES
        .iter()
        .find(|(name, _)| *name == figure)
        .unwrap_or(&FIGURES[0])
        .1
}

/// A name in a menu entry: `&` would mark a shortcut letter.
fn label(name: &str) -> String {
    name.replace('&', "&&")
}

fn menu(app: &AppHandle, snapshot: &Snapshot) -> tauri::Result<Menu<tauri::Wry>> {
    let mut menu = MenuBuilder::new(app).text("tray-open", t("OrbitBot öffnen", "Open OrbitBot"));
    if let Some(main) = &snapshot.main {
        menu = menu.text(
            "tray-message",
            format!(
                "{} {}",
                t("Neue Nachricht an", "New message to"),
                label(&main.name)
            ),
        );
        let approvals = match snapshot.approvals {
            0 => t("Keine offenen Freigaben", "No open approvals").to_string(),
            count => format!("{}: {count}", t("Offene Freigaben", "Open approvals")),
        };
        menu = menu.item(
            &MenuItemBuilder::with_id("tray-approvals", approvals)
                .enabled(snapshot.approvals > 0)
                .build(app)?,
        );
    }
    if !snapshot.recent.is_empty() {
        menu = menu.separator().item(
            &MenuItemBuilder::with_id("tray-recent", t("Zuletzt aktiv", "Recently active"))
                .enabled(false)
                .build(app)?,
        );
        for orbi in &snapshot.recent {
            menu = menu.text(format!("{ORBI}{}", orbi.id), label(&orbi.name));
        }
    }
    menu.separator()
        .text("settings", t("Einstellungen …", "Settings …"))
        .text(
            "check-updates",
            t("Nach Updates suchen …", "Check for Updates …"),
        )
        .separator()
        .quit_with_text(t("OrbitBot beenden", "Quit OrbitBot"))
        .build()
}

/// Puts the menu and the figure into the menu bar; again after a change and in another language.
pub fn show(app: &AppHandle, snapshot: Snapshot) -> tauri::Result<()> {
    let menu = menu(app, &snapshot)?;
    let icon = Image::from_bytes(png(&snapshot.figure))?;
    if let Some(tray) = app.tray_by_id(ID) {
        tray.set_menu(Some(menu))?;
        tray.set_icon(Some(icon))?;
        tray.set_icon_as_template(true)?;
    } else {
        tauri::tray::TrayIconBuilder::with_id(ID)
            .menu(&menu)
            .tooltip("OrbitBot")
            .icon(icon)
            .icon_as_template(true)
            .build(app)?;
    }
    *NOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(snapshot);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_menu_knows_the_main_orbi_the_last_ones_and_the_open_approvals() {
        let bots = json!([
            {"id":"a","name":"Ada","primary":false,"lastMessageAt":5,"figure":"nova"},
            {"id":"m","name":"Romy","primary":true,"lastMessageAt":1,"figure":"kirby"},
            {"id":"b","name":"Bea & Co","primary":false,"lastMessageAt":9},
            {"id":"n","name":"Never wrote","primary":false,"lastMessageAt":null},
            {"id":"x');alert(1","name":"Bad","primary":false,"lastMessageAt":99}
        ]);
        let found = read(&bots, &json!([{"botId":"a"},{"botId":"b"}]));
        assert_eq!(found.main.as_ref().unwrap().name, "Romy");
        assert_eq!(found.figure, "kirby");
        assert_eq!(
            found
                .recent
                .iter()
                .map(|o| o.id.as_str())
                .collect::<Vec<_>>(),
            ["b", "a"]
        );
        assert_eq!(found.approvals, 2);
        assert_eq!(found.approval_of.as_deref(), Some("bot:a"));
        let group = json!([{"botId":"a","chatType":"group","chatId":"g1"}]);
        assert_eq!(read(&bots, &group).approval_of.as_deref(), Some("group:g1"));
        let bad = json!([{"botId":"a","chatType":"group","chatId":"g');x("}]);
        assert_eq!(read(&bots, &bad).approval_of, None);
        assert_eq!(read(&json!({}), &json!([])), Snapshot::default());
        assert_eq!(label("Bea & Co"), "Bea && Co");
        let lost = offline(&found.figure);
        assert_eq!((lost.figure.as_str(), lost.main), ("kirby", None));
    }

    #[test]
    fn every_figure_has_an_icon_and_an_unknown_one_gets_the_first() {
        for (name, bytes) in FIGURES {
            assert_eq!(png(name), bytes);
            let image = Image::from_bytes(bytes).unwrap();
            assert_eq!((image.width(), image.height()), (36, 36), "{name}");
            // A template image shows its alpha only: a shape, not a filled square.
            let alpha: Vec<u8> = image.rgba().iter().skip(3).step_by(4).copied().collect();
            assert!(alpha.contains(&0) && alpha.contains(&255), "{name}");
        }
        assert_eq!(png("saturn"), FIGURES[0].1);
    }
}
