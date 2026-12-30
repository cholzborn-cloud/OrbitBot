//! Which page may call which app command, and where the window may navigate.
//!
//! Two layers guard the app commands (ADR 7):
//! 1. Tauri capabilities: `capabilities/local.json` for the bundled setup window and
//!    `capabilities/server.json` for the server UI behind the loopback tunnel.
//! 2. [`caller`] re-checks every call against the exact tunnel port, so another
//!    loopback service on a different port never gains app commands.

use tauri::Url;

/// Commands the server-hosted UI may call. Nothing else: no SSH target, no free file access. The three
/// `file_*` commands (ADR 25, ADR 43) take only an attachment id and an app of the list the app handed out before (`files.rs`).
pub const SERVER_COMMANDS: [&str; 31] = [
    "app_status",
    "permission_status",
    "request_permission",
    "open_permission_settings",
    "set_open_at_login",
    "set_background_work",
    "app_update_status",
    "app_update_check",
    "app_update_auto",
    "app_update_install",
    "get_app_icon",
    "set_app_icon",
    "get_app_theme",
    "set_app_theme",
    "set_app_language",
    "notify",
    "change_server",
    "file_open_with_apps",
    "file_open_with",
    "file_thumbnail",
    "file_original",
    "map_apps",
    "mac_apps",
    "mac_app_connect",
    "dictation_state",
    "dictation_install",
    "dictation_remove",
    "dictation_transcribe",
    "dictation_model",
    "mac_access_paused",
    "set_mac_access_paused",
];

/// Commands only the bundled setup window may call (connection settings).
pub const LOCAL_ONLY_COMMANDS: [&str; 7] = [
    "connection_status",
    "connect",
    "cancel_connect",
    "forget_server_key",
    "setup_server",
    "update_server",
    "drag_helper_done",
];

/// Origin of the page that issued a command.
#[derive(Debug, PartialEq, Eq)]
pub enum Caller {
    /// The bundled setup window (`tauri://localhost`).
    Local,
    /// The server UI on the current loopback tunnel.
    Server,
}

fn is_local(url: &Url) -> bool {
    (url.scheme() == "tauri" && url.host_str() == Some("localhost"))
        || (url.scheme() == "https" && url.host_str() == Some("tauri.localhost"))
}

fn is_tunnel(url: &Url, tunnel_port: Option<u16>) -> bool {
    url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && tunnel_port.is_some()
        && url.port() == tunnel_port
}

/// Classifies the calling page; `None` means the page may call nothing.
pub fn caller(url: &Url, tunnel_port: Option<u16>) -> Option<Caller> {
    if is_local(url) {
        Some(Caller::Local)
    } else if is_tunnel(url, tunnel_port) {
        Some(Caller::Server)
    } else {
        None
    }
}

/// Whether `caller` may run `command`. The bundled window may run every app command,
/// the server UI only [`SERVER_COMMANDS`].
pub fn allowed(caller: Option<Caller>, command: &str) -> bool {
    match caller {
        Some(Caller::Local) => {
            SERVER_COMMANDS.contains(&command) || LOCAL_ONLY_COMMANDS.contains(&command)
        }
        Some(Caller::Server) => SERVER_COMMANDS.contains(&command),
        None => false,
    }
}

/// Whether the page at `url` may run `command`. `last_port` is the one of the newest connection, also
/// after it ended: the page that is still open may then leave for the setup page, and nothing else.
pub fn may(url: &Url, tunnel_port: Option<u16>, last_port: Option<u16>, command: &str) -> bool {
    allowed(caller(url, tunnel_port), command)
        || (command == "change_server" && is_tunnel(url, last_port))
}

/// What the main window does with a requested navigation.
#[derive(Debug, PartialEq, Eq)]
pub enum Navigation {
    /// Load it in the app window.
    Allow,
    /// Hand it to macOS instead: the default browser, the mail app, a map app or the phone.
    Browser,
    /// Ignore it.
    Deny,
}

/// Links that leave the window: web and mail, a phone number (macOS asks before it calls) and the map
/// apps the place card offers (`core/map-apps.js`).
pub fn opens_outside(scheme: &str) -> bool {
    matches!(scheme, "https" | "http" | "mailto" | "tel")
        || crate::files::MAP_SCHEMES.contains(&scheme)
}

/// `last_port` as in [`may`]: a reload while the connection is down stays on the page that is open,
/// which tries again by itself.
pub fn navigation(url: &Url, tunnel_port: Option<u16>, last_port: Option<u16>) -> Navigation {
    // Only about:blank among the special schemes: data:, blob: and other about: pages get no
    // app commands anyway, but must not replace the app's top-level page either.
    if caller(url, tunnel_port).is_some() || url.as_str() == "about:blank" {
        Navigation::Allow
    } else if is_tunnel(url, last_port) {
        Navigation::Deny
    } else if opens_outside(url.scheme()) {
        Navigation::Browser
    } else {
        Navigation::Deny
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn url(text: &str) -> Url {
        text.parse().unwrap()
    }

    #[test]
    fn only_the_current_tunnel_port_counts_as_server() {
        let port = Some(7420);
        assert_eq!(
            caller(&url("http://127.0.0.1:7420/"), port),
            Some(Caller::Server)
        );
        assert_eq!(
            caller(&url("http://127.0.0.1:7420/#bot=1"), port),
            Some(Caller::Server)
        );
        assert_eq!(caller(&url("http://127.0.0.1:7421/"), port), None);
        assert_eq!(caller(&url("http://127.0.0.1/"), port), None);
        assert_eq!(caller(&url("https://127.0.0.1:7420/"), port), None);
        assert_eq!(caller(&url("http://localhost:7420/"), port), None);
        assert_eq!(caller(&url("http://127.0.0.1:7420/"), None), None);
        assert_eq!(caller(&url("http://evil.example/"), port), None);
    }

    #[test]
    fn the_server_ui_cannot_change_the_ssh_connection() {
        assert!(allowed(Some(Caller::Server), "notify"));
        assert!(allowed(Some(Caller::Server), "change_server"));
        assert!(allowed(Some(Caller::Server), "set_app_theme"));
        assert!(allowed(Some(Caller::Local), "get_app_theme"));
        assert!(!allowed(Some(Caller::Server), "connect"));
        assert!(!allowed(Some(Caller::Server), "connection_status"));
        assert!(!allowed(Some(Caller::Server), "unknown"));
        assert!(allowed(Some(Caller::Local), "connect"));
        assert!(allowed(Some(Caller::Local), "notify"));
        assert!(!allowed(None, "app_status"));
    }

    #[test]
    fn bundled_pages_are_local() {
        assert_eq!(
            caller(&url("tauri://localhost/index.html"), None),
            Some(Caller::Local)
        );
        assert_eq!(
            caller(&url("https://tauri.localhost/"), None),
            Some(Caller::Local)
        );
        assert_eq!(caller(&url("tauri://evil.example/"), None), None);
    }

    #[test]
    fn the_page_of_a_lost_connection_stays_and_may_only_leave() {
        let page = url("http://127.0.0.1:7420/#bot=1");
        // The connection is gone, or came back on another port.
        for now in [None, Some(7421)] {
            assert!(may(&page, now, Some(7420), "change_server"));
            for command in SERVER_COMMANDS.iter().chain(&LOCAL_ONLY_COMMANDS) {
                if *command != "change_server" {
                    assert!(!may(&page, now, Some(7420), command), "{command}");
                }
            }
            // Neither a dead page in the browser nor a stranger on that port in the window.
            assert_eq!(navigation(&page, now, Some(7420)), Navigation::Deny);
        }
        assert!(may(&page, Some(7420), Some(7420), "notify"));
        assert_eq!(navigation(&page, Some(7420), Some(7420)), Navigation::Allow);
        let other = url("http://127.0.0.1:8080/");
        assert!(!may(&other, None, Some(7420), "change_server"));
        assert_eq!(navigation(&other, None, Some(7420)), Navigation::Browser);
    }

    #[test]
    fn foreign_pages_open_in_the_browser() {
        let port = Some(7420);
        let navigation = |url: &Url, port| navigation(url, port, port);
        assert_eq!(
            navigation(&url("http://127.0.0.1:7420/"), port),
            Navigation::Allow
        );
        assert_eq!(
            navigation(&url("tauri://localhost/index.html"), port),
            Navigation::Allow
        );
        assert_eq!(navigation(&url("about:blank"), port), Navigation::Allow);
        // The frame of an HTML preview (ADR 51). A page in it cannot open a frame of its own with `srcdoc`.
        assert_eq!(
            navigation(
                &url("http://127.0.0.1:7420/api/attachments/a1/preview"),
                port
            ),
            Navigation::Allow
        );
        for page in [
            "data:text/html,<h1>x</h1>",
            "blob:http://127.0.0.1:7420/1",
            "about:srcdoc",
        ] {
            assert_eq!(navigation(&url(page), port), Navigation::Deny, "{page}");
        }
        assert_eq!(
            navigation(&url("https://connect.composio.dev/x"), port),
            Navigation::Browser
        );
        assert_eq!(
            navigation(&url("http://127.0.0.1:8080/"), port),
            Navigation::Browser
        );
        assert_eq!(
            navigation(&url("file:///etc/passwd"), port),
            Navigation::Deny
        );
        assert_eq!(navigation(&url("ssh://host"), port), Navigation::Deny);
        for link in [
            "tel:+4989242875",
            "maps://?q=Caf%C3%A9",
            "comgooglemaps://?q=x",
            "waze://?q=x",
        ] {
            assert_eq!(navigation(&url(link), port), Navigation::Browser, "{link}");
        }
        for link in [
            "facetime://x",
            "shortcuts://run",
            "x-apple.systempreferences:x",
        ] {
            assert_eq!(navigation(&url(link), port), Navigation::Deny, "{link}");
        }
    }

    fn capability(text: &str) -> (Vec<String>, Value) {
        let value: Value = serde_json::from_str(text).unwrap();
        let permissions = value["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_str().unwrap().to_string())
            .collect();
        (permissions, value)
    }

    fn allow(command: &str) -> String {
        format!("allow-{}", command.replace('_', "-"))
    }

    #[test]
    fn server_capability_is_exactly_the_allowlist() {
        let (permissions, value) = capability(include_str!("../capabilities/server.json"));
        // ADR 8: the Figma window bar and sidebar top drag the window.
        let mut expected: Vec<String> = SERVER_COMMANDS.iter().map(|c| allow(c)).collect();
        expected.push("core:window:allow-start-dragging".into());
        expected.push("core:window:allow-internal-toggle-maximize".into());
        assert_eq!(permissions, expected);
        assert_eq!(
            value["remote"]["urls"],
            serde_json::json!(["http://127.0.0.1:*"])
        );
        assert_eq!(value["windows"], serde_json::json!(["main"]));
        for command in LOCAL_ONLY_COMMANDS {
            assert!(
                !permissions.contains(&allow(command)),
                "{command} must stay local"
            );
        }
    }

    #[test]
    fn local_capability_has_no_remote_urls() {
        let (permissions, value) = capability(include_str!("../capabilities/local.json"));
        assert!(value.get("remote").is_none());
        for command in SERVER_COMMANDS.iter().chain(&LOCAL_ONLY_COMMANDS) {
            assert!(
                permissions.contains(&allow(command)),
                "{command} missing locally"
            );
        }
    }

    #[test]
    fn every_command_is_declared_once_in_the_build_manifest() {
        let build = include_str!("../build.rs");
        for command in SERVER_COMMANDS.iter().chain(&LOCAL_ONLY_COMMANDS) {
            assert_eq!(
                build.matches(&format!("\"{command}\"")).count(),
                1,
                "{command}"
            );
        }
    }
}
