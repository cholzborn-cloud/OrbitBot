use std::io::{BufRead, BufReader, Write};
use std::process::Stdio;
use std::sync::{Arc, Weak};
use std::time::Duration;

use crate::approvals::{Risk, RiskReason};
use serde_json::{Value, json};

use crate::db::{ApprovalRule, McpServer, Message, Report};
use crate::error::ApiError;
use crate::outbound::{Draft, DraftFile};
use crate::runner::App;
use axum::http::StatusCode;

pub const COMPOSIO_API: &str = "https://backend.composio.dev/api/v3.1";
/// The dashboard opens the last project; its API keys live at /<org>/<project>/api-keys.
pub const COMPOSIO_KEY_URL: &str = "https://dashboard.composio.dev";
pub const COMPOSIO_HELP_URL: &str =
    "https://docs.composio.dev/reference/authenticating-to-composio";
/// Plugin store suggestions and the setup's one-click tiles, in this order.
pub const SUGGESTED: [&str; 7] = [
    "gmail",
    "googlecalendar",
    "notion",
    "slack",
    "github",
    "googledrive",
    "todoist",
];
/// Connected apps a check-in looks at (ADR 40), by a part of their name.
const LOOK_AT: [(&str, &[&str]); 4] = [
    ("calendar", &["calendar", "kalender", "caldav", "outlook"]),
    ("mail", &["mail", "outlook"]),
    (
        "tasks",
        &[
            "todo", "task", "remind", "erinner", "ticktick", "trello", "asana", "linear", "jira",
            "clickup", "notion",
        ],
    ),
    ("chat", &["slack", "teams"]),
];

/// A connected app and what a check-in may find in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Service {
    pub name: String,
    pub kind: &'static str,
}

fn looks_at(name: &str) -> impl Iterator<Item = Service> {
    let lower = name.to_lowercase();
    LOOK_AT
        .iter()
        .filter(move |(_, parts)| parts.iter().any(|part| lower.contains(part)))
        .map(move |(kind, _)| Service {
            name: name.to_string(),
            kind,
        })
}

/// Store categories: the seven of Figma 07 (decided by the user on 2026-11-26) plus three that
/// keep business, money and everything else out of them, so every entry has one (0.5.15).
pub const CATEGORIES: [&str; 10] = [
    "Nachrichten",
    "Planung",
    "Dateien",
    "Wissen",
    "Entwicklung",
    "Design",
    "Musik",
    "Geschäft",
    "Finanzen",
    "Weitere",
];

/// The apps people look for first, most important first: they stand on top of the store and of
/// their category, behind the connected ones.
const IMPORTANT: [&str; 46] = [
    "gmail",
    "googlecalendar",
    "outlook",
    "googledrive",
    "slack",
    "notion",
    "github",
    "whatsapp",
    "telegram",
    "microsoft_teams",
    "discord",
    "todoist",
    "googledocs",
    "googlesheets",
    "googleslides",
    "dropbox",
    "one_drive",
    "icloud",
    "zoom",
    "googlemeet",
    "calendly",
    "asana",
    "trello",
    "clickup",
    "linear",
    "jira",
    "confluence",
    "evernote",
    "gitlab",
    "vercel",
    "supabase",
    "figma",
    "canva",
    "miro",
    "spotify",
    "apple_music",
    "youtube",
    "hubspot",
    "salesforce",
    "linkedin",
    "mailchimp",
    "shopify",
    "stripe",
    "paypal",
    "quickbooks",
    "xero",
];

/// The catalogue on disk (`DATA_DIR/plugin-catalogue.json`), so the store shows at once, also
/// after a restart.
const CATALOGUE_FILE: &str = "plugin-catalogue.json";
/// A catalogue younger than this is not fetched again; the account states are.
const CATALOGUE_FRESH_MS: i64 = 5 * 60 * 1000;
const CATALOGUE_PAGE: usize = 1000;
const CATALOGUE_PAGES: usize = 40;
/// One download of the catalogue at a time.
static CATALOGUE_REFRESH: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// Held only while the file is written or removed, so a key change never waits for a download.
static CATALOGUE_FILE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Tells two Composio keys apart without keeping one.
fn key_print(key: &str) -> String {
    use hmac::Mac;
    let mut mac = hmac::Hmac::<sha1::Sha1>::new_from_slice(key.as_bytes())
        .expect("HMAC takes a key of any length");
    mac.update(b"plugin-catalogue");
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[derive(serde::Serialize, serde::Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
struct Catalogue {
    /// Which Composio key this belongs to (`key_print`, never the key itself).
    #[serde(default)]
    key: String,
    /// When the fetch that read these accounts began.
    #[serde(default)]
    accounts_ms: i64,
    /// When the toolkits were fetched.
    fetched_ms: i64,
    /// Only what a store entry needs (`trimmed_toolkit`).
    toolkits: Vec<Value>,
    /// The toolkit and state of each account, nothing else.
    accounts: Vec<Value>,
}

pub struct PluginSender(Weak<App>);

impl PluginSender {
    pub fn new(app: &Arc<App>) -> Self {
        Self(Arc::downgrade(app))
    }
}

impl crate::outbound::Sender for PluginSender {
    fn send(&self, bot_id: &str, draft: &Draft) -> Result<(), ApiError> {
        let app = self.0.upgrade().ok_or("OrbitBot is stopping")?;
        app.execute_delivery(bot_id, draft).map(|_| ())
    }

    fn pin(&self, draft: &Draft) -> Result<(Draft, Option<String>), ApiError> {
        let app = self.0.upgrade().ok_or("OrbitBot is stopping")?;
        app.pin_delivery(draft)
    }

    fn mailbox(&self, draft: &Draft) -> Result<Option<crate::outbound::Mailbox>, ApiError> {
        let app = self.0.upgrade().ok_or("OrbitBot is stopping")?;
        app.mailbox_for(draft)
    }
}

impl App {
    pub fn installation_user_id(&self) -> String {
        self.db.meta("composio_user_id").unwrap_or_else(|| {
            let id = format!("orbitbot_{}", crate::short_id());
            self.db
                .set_meta("composio_user_id", &id)
                .report("remember the installation id");
            id
        })
    }

    fn composio_key(&self) -> Result<String, ApiError> {
        self.vault
            .value_by_name(&self.db, "composio", "value")
            .map_err(|_| {
                ApiError::bad(
                    "composio_key_missing",
                    "Add an API-key vault entry named `composio` with field `value` first",
                )
            })
    }

    fn composio(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, ApiError> {
        let key = self.composio_key()?;
        self.composio_with(&key, method, path, body)
    }

    fn composio_with(
        &self,
        key: &str,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, ApiError> {
        self.composio_call(key, method, path, body)
            .map_err(|failed| failed.error)
    }

    fn composio_call(
        &self,
        key: &str,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, CallFailed> {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(45))
            .build()
            .map_err(|error| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
        let url = format!("{}{path}", self.cfg.composio_url);
        let request = match method {
            "GET" => client.get(url),
            "POST" => client.post(url),
            "PATCH" => client.patch(url),
            "DELETE" => client.delete(url),
            _ => {
                return Err(ApiError::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Unsupported Composio method",
                )
                .into());
            }
        };
        let request = request.header("x-api-key", key);
        let request = match body {
            Some(body) => request.json(body),
            None => request,
        };
        let response = request.send().map_err(|error| {
            let message = self
                .vault
                .mask(&format!("Composio request failed: {error}"));
            CallFailed {
                unclear: !error.is_connect(),
                error: if error.is_timeout() {
                    ApiError::timeout("upstream_timeout", message)
                } else {
                    ApiError::upstream("composio_unreachable", message)
                },
            }
        })?;
        let status = response.status();
        let text = response.text().map_err(|error| CallFailed {
            unclear: true,
            error: ApiError::upstream("composio_unreachable", error.to_string()),
        })?;
        let value: Value = serde_json::from_str(&text)
            .unwrap_or_else(|_| json!({"message":self.vault.mask(&text)}));
        if status.is_success() {
            Ok(self.vault.mask_json(&value))
        } else {
            Err(CallFailed {
                // A server error may come after the message went out.
                unclear: status.is_server_error() || status.as_u16() == 408,
                error: composio_failure(
                    status,
                    self.vault.mask(&format!("Composio HTTP {status}: {value}")),
                ),
            })
        }
    }

    // Setup: the Composio project key

    /// Setup state for the key step. `check` asks Composio whether the stored key still works.
    pub fn composio_setup(&self, check: bool) -> Value {
        let configured = self.db.vault_entry_by_name("composio").is_some();
        let mut value = json!({
            "configured":configured,
            "keyUrl":COMPOSIO_KEY_URL,
            "helpUrl":COMPOSIO_HELP_URL,
            "steps":[
                "Bei Composio anmelden oder kostenlos registrieren.",
                "Im Projekt links „API Keys“ öffnen und einen neuen Schlüssel erstellen.",
                "Beim Erstellen überall „Read & Write“ erlauben, sonst kann OrbitBot nichts verbinden.",
                "Den Schlüssel kopieren und hier einfügen."
            ]
        });
        if check && configured {
            match self.composio("GET", "/auth_configs?limit=1", None) {
                Ok(_) => value["valid"] = json!(true),
                Err(error) if composio_needs_setup(&error) => value["valid"] = json!(false),
                Err(error) => value["error"] = json!(error.error),
            }
        }
        value
    }

    /// Checks the key with Composio first and only then stores it as vault entry `composio`.
    pub fn set_composio_key(&self, key: &str) -> Result<Value, ApiError> {
        // Accept a pasted env line such as `COMPOSIO_API_KEY="ak_…"`.
        let key = key.trim();
        let key = match key.split_once('=') {
            Some((name, value))
                if !name.is_empty()
                    && name
                        .chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || ch == '_') =>
            {
                value.trim().trim_matches(['"', '\''])
            }
            _ => key,
        };
        if key.len() < 10 || key.len() > 4096 || key.chars().any(char::is_whitespace) {
            return Err(ApiError::bad(
                "composio_key_invalid",
                "This does not look like a Composio API key",
            ));
        }
        match self.composio_with(key, "GET", "/auth_configs?limit=1", None) {
            Ok(_) => {}
            Err(error) if error.code == "composio_key_rejected" => {
                return Err(ApiError::bad(
                    "composio_key_rejected",
                    "Composio rejected this API key. Copy the project key again.",
                ));
            }
            Err(mut error) => {
                error.error = error.error.replace(key, "[secret]");
                return Err(error);
            }
        }
        let existing = self
            .db
            .vault_entry_by_name("composio")
            .map(|entry| entry.id);
        self.vault.save(
            &self.db,
            existing.as_deref(),
            "composio",
            "api_key",
            &json!({"value":key}),
        )?;
        self.forget_catalogue();
        let mut value = self.composio_setup(false);
        value["valid"] = json!(true);
        Ok(value)
    }

    pub fn delete_composio_key(&self) -> Result<Value, ApiError> {
        if let Some(entry) = self.db.vault_entry_by_name("composio") {
            self.vault.delete(&self.db, &entry.id)?;
        }
        self.forget_catalogue();
        Ok(self.composio_setup(false))
    }

    /// The argument names of a Composio tool, from its schema (`GET /tools/{slug}`).
    pub fn composio_tool_properties(&self, slug: &str) -> Result<Vec<String>, ApiError> {
        safe_slug(slug)?;
        let detail = self.composio("GET", &format!("/tools/{slug}"), None)?;
        let schema = detail
            .get("input_parameters")
            .or_else(|| detail.get("inputParameters"))
            .unwrap_or(&Value::Null);
        Ok(schema["properties"]
            .as_object()
            .map(|properties| properties.keys().cloned().collect())
            .unwrap_or_default())
    }

    pub fn connected_accounts(&self) -> Result<Vec<Value>, ApiError> {
        let user_id = self.installation_user_id();
        let value = self.composio(
            "GET",
            &format!("/connected_accounts?user_ids={user_id}&limit=1000"),
            None,
        )?;
        Ok(own_accounts(&value, &user_id))
    }

    /// The connected apps a check-in of this Orbi may read without a card: calendar, mail, tasks and
    /// messages. Without a Composio key only its own MCP servers count.
    pub fn services_to_look_at(&self, bot_id: &str) -> Result<Vec<Service>, ApiError> {
        let mut names: Vec<String> = match self.connected_accounts() {
            Ok(accounts) => accounts
                .iter()
                .filter(|account| account_status(account) == "ACTIVE")
                .filter_map(account_toolkit)
                .collect(),
            Err(error) if composio_needs_setup(&error) => Vec::new(),
            Err(error) => return Err(error),
        };
        names.sort();
        names.dedup();
        let mut found: Vec<Service> = names.iter().flat_map(|name| looks_at(name)).collect();
        for server in self.db.mcp_servers() {
            found.extend(looks_at(&server.name).map(|service| Service {
                name: format!("mcp__{}", service.name),
                ..service
            }));
        }
        found.retain(|service| self.reads_without_card(bot_id, &service.name));
        Ok(found)
    }

    /// Whether a look at this app raises no card. It would in the mode "ask" or with an "ask
    /// first" rule, and a card nobody expects is worse than no look.
    pub fn reads_without_card(&self, bot_id: &str, name: &str) -> bool {
        let tool = if name.starts_with("mcp__") {
            format!("{name}__list_events")
        } else {
            format!("{}_LIST_EVENTS", name.to_uppercase())
        };
        let risk = self.plugin_risk(bot_id, &tool, &json!({}));
        self.allowed_without_card(bot_id, &risk, "").is_some()
    }

    /// The accounts as the app and an Orbi may see them (`public_account`), each with its toolkit.
    pub fn public_accounts(&self) -> Result<Vec<Value>, ApiError> {
        let accounts = self.connected_accounts()?;
        Ok(accounts.iter().map(public_account_of).collect())
    }

    /// The plugin store: Composio toolkits with connection status, then custom MCP servers.
    pub fn list_plugins(&self, filter: &PluginFilter) -> Result<Value, ApiError> {
        if filter.all && !filter.connected {
            return self.catalogue_list(filter.known);
        }
        let mut plugins = Vec::new();
        let mut composio_configured = true;
        let mut next_cursor = Value::Null;
        let accounts = match self.connected_accounts() {
            Ok(accounts) => accounts,
            Err(error) if composio_needs_setup(&error) => {
                composio_configured = false;
                Vec::new()
            }
            Err(error) => return Err(error),
        };
        let query = filter.q.as_deref().unwrap_or("").trim().to_lowercase();
        if composio_configured && filter.connected {
            let mut slugs: Vec<String> = accounts
                .iter()
                .filter(|account| account_status(account) == "ACTIVE")
                .filter_map(account_toolkit)
                .collect();
            slugs.sort();
            slugs.dedup();
            for toolkit in self.toolkits(&slugs) {
                plugins.push(toolkit_entry(&toolkit, &accounts));
            }
            plugins.retain(|plugin| query.is_empty() || matches_query(plugin, &query));
        } else if composio_configured {
            let mut path = format!(
                "/toolkits?sort_by=usage&limit={}",
                filter.limit.unwrap_or(100).clamp(1, 1000)
            );
            if !query.is_empty() {
                path.push_str(&format!("&search={}", crate::text::percent_encode(&query)));
            }
            if let Some(cursor) = filter.cursor.as_deref().filter(|c| !c.is_empty()) {
                path.push_str(&format!("&cursor={}", crate::text::percent_encode(cursor)));
            }
            let value = self.composio("GET", &path, None)?;
            next_cursor = value["next_cursor"].clone();
            for toolkit in items(&value) {
                plugins.push(toolkit_entry(&toolkit, &accounts));
            }
        }
        if filter.cursor.as_deref().is_none_or(str::is_empty) {
            plugins.extend(
                self.custom_entries()
                    .into_iter()
                    .filter(|entry| query.is_empty() || matches_query(entry, &query)),
            );
        }
        hide_composio(&mut plugins);
        if let Some(category) = filter.category.as_deref().filter(|c| !c.is_empty()) {
            plugins.retain(|plugin| plugin["category"] == category);
        }
        Ok(json!({
            "plugins":plugins, "composioConfigured":composio_configured,
            "categories":CATEGORIES, "nextCursor":next_cursor
        }))
    }

    fn custom_entries(&self) -> Vec<Value> {
        self.db
            .mcp_servers()
            .into_iter()
            .map(|server| {
                json!({
                    "slug":server.name, "name":server.name, "description":"Custom MCP server",
                    "kind":server.kind, "category":"Entwicklung", "custom":true, "id":server.id,
                    "connectionStatus":self.mcp_status(&server)
                })
            })
            .collect()
    }

    /// The whole store in one list: connected first, then the important apps, then the rest as
    /// Composio ranks them by use; own MCP servers last. `known` answers from disk without
    /// asking Composio (`known:false` when there is nothing yet), otherwise the accounts are
    /// read live and an old catalogue is fetched again.
    fn catalogue_list(&self, known: bool) -> Result<Value, ApiError> {
        let mut configured = self.db.vault_entry_by_name("composio").is_some();
        let stored = self.stored_catalogue();
        let mut have = stored.is_some();
        let mut catalogue = stored.unwrap_or_default();
        if configured && !known {
            match self.refresh_catalogue() {
                Ok(fresh) => {
                    catalogue = fresh;
                    have = true;
                }
                Err(error) if composio_needs_setup(&error) => {
                    configured = false;
                    self.forget_catalogue();
                }
                Err(error) => return Err(error),
            }
        }
        if !configured {
            catalogue = Catalogue::default();
            have = true;
        }
        let mut plugins: Vec<Value> = catalogue
            .toolkits
            .iter()
            .map(|toolkit| toolkit_entry(toolkit, &catalogue.accounts))
            .collect();
        hide_composio(&mut plugins);
        // A stable sort: within a rank Composio's order (by use) stays.
        plugins.sort_by_key(store_rank);
        plugins.extend(self.custom_entries());
        Ok(json!({
            "plugins":plugins, "composioConfigured":configured, "known":have,
            "categories":CATEGORIES, "nextCursor":Value::Null
        }))
    }

    fn catalogue_path(&self) -> std::path::PathBuf {
        self.cfg.data_dir.join(CATALOGUE_FILE)
    }

    /// The stored catalogue, if it belongs to the key in the vault now: a key changed or removed
    /// anywhere (setup or Tresor) makes it worthless.
    fn stored_catalogue(&self) -> Option<Catalogue> {
        let print = key_print(&self.composio_key().ok()?);
        let stored: Catalogue =
            serde_json::from_slice(&std::fs::read(self.catalogue_path()).ok()?).ok()?;
        (stored.key == print).then_some(stored)
    }

    fn forget_catalogue(&self) {
        let _file = CATALOGUE_FILE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::fs::remove_file(self.catalogue_path()).ok();
    }

    /// The accounts live and, when old, the toolkits of every page. A failed or short answer
    /// keeps the stored catalogue as it was.
    fn refresh_catalogue(&self) -> Result<Catalogue, ApiError> {
        let arrived = chrono::Utc::now().timestamp_millis();
        let _one = CATALOGUE_REFRESH
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = self.composio_key()?;
        let stored = self.stored_catalogue();
        // Who waited here takes what was fetched after they asked.
        if let Some(fresh) = stored
            .as_ref()
            .filter(|stored| stored.accounts_ms > arrived)
        {
            return Ok(fresh.clone());
        }
        let began = chrono::Utc::now().timestamp_millis();
        let accounts = self
            .connected_accounts()?
            .iter()
            .filter_map(|account| {
                let toolkit = account_toolkit(account)?;
                Some(json!({"toolkit":{"slug":toolkit}, "status":account_status(account)}))
            })
            .collect();
        let mut catalogue = stored.unwrap_or_default();
        catalogue.key = key_print(&key);
        catalogue.accounts = accounts;
        catalogue.accounts_ms = began;
        if catalogue.toolkits.is_empty() || began - catalogue.fetched_ms >= CATALOGUE_FRESH_MS {
            match self.all_toolkits() {
                Ok(toolkits) => {
                    catalogue.toolkits = toolkits;
                    catalogue.fetched_ms = began;
                }
                // The catalogue at hand is better than none; the next request tries again.
                Err(error) if catalogue.toolkits.is_empty() || composio_needs_setup(&error) => {
                    return Err(error);
                }
                Err(_) => {}
            }
        }
        self.store_catalogue(&catalogue);
        Ok(catalogue)
    }

    /// Writes the catalogue, unless the key changed while it was fetched.
    fn store_catalogue(&self, catalogue: &Catalogue) {
        let _file = CATALOGUE_FILE_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.composio_key().ok().map(|key| key_print(&key)).as_ref() != Some(&catalogue.key) {
            return;
        }
        let path = self.catalogue_path();
        let part = path.with_extension("json.part");
        // A store that cannot be kept is only slower the next time.
        if let Ok(bytes) = serde_json::to_vec(catalogue)
            && std::fs::write(&part, bytes).is_ok()
        {
            std::fs::rename(&part, &path).ok();
        }
    }

    /// Every page, or an error: a list that is cut short never stands in for the whole one.
    fn all_toolkits(&self) -> Result<Vec<Value>, ApiError> {
        let short = || {
            ApiError::upstream(
                "composio_unreachable",
                "Composio did not send the whole catalogue".to_string(),
            )
        };
        let mut toolkits = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut cursors = std::collections::HashSet::new();
        let mut cursor = String::new();
        for _ in 0..CATALOGUE_PAGES {
            let mut path = format!("/toolkits?sort_by=usage&limit={CATALOGUE_PAGE}");
            if !cursor.is_empty() {
                path.push_str(&format!("&cursor={}", crate::text::percent_encode(&cursor)));
            }
            let value = self.composio("GET", &path, None)?;
            if value.get("items").and_then(Value::as_array).is_none() {
                return Err(short());
            }
            for toolkit in items(&value) {
                if text(&toolkit, &["slug"]).is_some_and(|slug| seen.insert(slug)) {
                    toolkits.push(trimmed_toolkit(&toolkit));
                }
            }
            match value["next_cursor"].as_str() {
                Some(next) if !next.is_empty() => {
                    if !cursors.insert(next.to_string()) {
                        return Err(short());
                    }
                    cursor = next.to_string();
                }
                _ if toolkits.is_empty() => return Err(short()),
                _ => return Ok(toolkits),
            }
        }
        Err(short())
    }

    /// Suggested plugins in a fixed order, with their connection status.
    pub fn plugin_suggestions(&self) -> Result<Value, ApiError> {
        let accounts = self.connected_accounts()?;
        let slugs = SUGGESTED.map(String::from);
        let plugins: Vec<Value> = self
            .toolkits(&slugs)
            .iter()
            .map(|toolkit| toolkit_entry(toolkit, &accounts))
            .collect();
        Ok(json!({"plugins":plugins}))
    }

    /// Toolkit details for several slugs, fetched in parallel. Unknown slugs are skipped.
    fn toolkits(&self, slugs: &[String]) -> Vec<Value> {
        std::thread::scope(|scope| {
            let handles: Vec<_> = slugs
                .iter()
                .filter(|slug| safe_slug(slug).is_ok())
                .map(|slug| {
                    scope.spawn(move || self.composio("GET", &format!("/toolkits/{slug}"), None))
                })
                .collect();
            handles
                .into_iter()
                .filter_map(|handle| handle.join().ok().and_then(Result::ok))
                .collect()
        })
    }

    /// One plugin for the store's detail page: entry and accounts.
    /// The own MCP server a plugin address means. An own server may carry the name of an app:
    /// `kind` ("app" or "mcp") says which one; without it the own server wins, as it always did.
    fn own_server(&self, plugin: &str, kind: Option<&str>) -> Result<Option<McpServer>, ApiError> {
        if kind == Some("app") {
            return Ok(None);
        }
        match self.db.mcp_server(plugin) {
            None if kind == Some("mcp") => {
                Err(ApiError::not_found("not_found", "MCP server not found"))
            }
            server => Ok(server),
        }
    }

    #[cfg(test)]
    pub fn plugin_detail(&self, plugin: &str) -> Result<Value, ApiError> {
        self.plugin_detail_of(plugin, None)
    }

    pub fn plugin_detail_of(&self, plugin: &str, kind: Option<&str>) -> Result<Value, ApiError> {
        if let Some(server) = self.own_server(plugin, kind)? {
            return Ok(json!({
                "slug":server.name, "name":server.name, "description":"Custom MCP server",
                "kind":server.kind, "category":"Entwicklung", "custom":true, "id":server.id,
                "url":server.url, "command":server.command, "args":server.args,
                "connectionStatus":self.mcp_status(&server), "accounts":[]
            }));
        }
        safe_slug(plugin)?;
        let toolkit = self.composio("GET", &format!("/toolkits/{plugin}"), None)?;
        let all = self.connected_accounts()?;
        let mut entry = toolkit_entry(&toolkit, &all);
        entry["accounts"] = json!(
            all.iter()
                .filter(|account| account_toolkit(account).as_deref() == Some(&slug_of(plugin)))
                .map(public_account)
                .collect::<Vec<_>>()
        );
        Ok(entry)
    }

    #[cfg(test)]
    pub fn plugin_actions(&self, plugin: &str) -> Result<Value, ApiError> {
        self.plugin_actions_of(plugin, None)
    }

    /// The plugin's tools with what an Orbi may do without asking ("allowed") or only after a card ("ask").
    pub fn plugin_actions_of(&self, plugin: &str, kind: Option<&str>) -> Result<Value, ApiError> {
        let custom = self.own_server(plugin, kind)?.is_some();
        let tools = if custom {
            let result = self.plugin_tools(plugin)?;
            result["tools"].as_array().cloned().unwrap_or_default()
        } else {
            self.composio_tools(plugin)?.0
        };
        let rules = self.db.approval_rules();
        let actions: Vec<Value> = tools
            .iter()
            .filter_map(|tool| {
                let id = text(tool, &["slug", "name"])?;
                let wrapped = if custom {
                    format!("mcp__{plugin}__{id}")
                } else {
                    format!("mcp__composio__{id}")
                };
                let risk = match crate::approvals::classify_tool(&wrapped, &json!({})) {
                    // Reasons that ask nobody by default run freely (2026-12-16).
                    risk @ Risk::Ask { .. } if !crate::approvals::asks_by_default(&risk) => {
                        Risk::Free
                    }
                    risk => risk,
                };
                let risk = tighten_risk(risk, &rules, "", &wrapped, &json!({}));
                let read_only = tool["annotations"]["readOnlyHint"] == true
                    || tool["tags"]
                        .as_array()
                        .is_some_and(|tags| tags.iter().any(|tag| tag == "readOnlyHint"));
                Some(json!({
                    "id":id,
                    "label":text(tool, &["name", "title"]).unwrap_or_else(|| id.clone()),
                    "description":text(tool, &["description"]).unwrap_or_default(),
                    "readOnly":read_only,
                    "access":if risk == Risk::Free { "allowed" } else { "ask" }
                }))
            })
            .collect();
        Ok(json!({"actions":actions}))
    }

    /// The tools of a Composio toolkit, and whether the list is complete. Large toolkits (Outlook
    /// has 300+ tools, GitHub 1300+) span several pages.
    fn composio_tools(&self, plugin: &str) -> Result<(Vec<Value>, bool), ApiError> {
        safe_slug(plugin)?;
        let mut tools = Vec::new();
        let mut cursor = String::new();
        for _ in 0..10 {
            let value = self.composio(
                "GET",
                &format!("/tools?toolkit_slug={plugin}&limit=200{cursor}"),
                None,
            )?;
            tools.extend(items(&value));
            match value["next_cursor"]
                .as_str()
                .filter(|next| !next.is_empty())
            {
                Some(next) => cursor = format!("&cursor={}", crate::text::percent_encode(next)),
                None => return Ok((tools, true)),
            }
        }
        Ok((tools, false))
    }

    /// What `botctl plugin tools` shows. A long list is short per tool (`short_tool`): in full it
    /// would be megabytes.
    pub fn plugin_tools(&self, plugin: &str) -> Result<Value, ApiError> {
        if let Some(server) = self.db.mcp_server(plugin) {
            return self
                .mcp_call(&server, "tools/list", json!({}))
                .map_err(|failed| failed.error);
        }
        let (mut tools, complete) = self.composio_tools(plugin)?;
        if tools.len() > WHOLE_TOOLS {
            let hints = tools.len() <= HINTED_TOOLS;
            tools = tools.iter().map(|tool| short_tool(tool, hints)).collect();
        }
        if !complete {
            tools.push(
                json!({"note":"This list is cut off: the plugin has more tools than shown here."}),
            );
        }
        Ok(json!(tools))
    }

    /// One-click connect. Returns `connected` right away when an active account exists (unless
    /// `additional`) or the service needs no sign-in; otherwise a hosted sign-in `url` and the
    /// pending `accountId` to poll with `plugin_status`. With a bot it also shows a connect card.
    pub fn connect_plugin(
        &self,
        bot_id: Option<&str>,
        plugin: &str,
        additional: bool,
    ) -> Result<Value, ApiError> {
        safe_slug(plugin)?;
        let toolkit = self.composio("GET", &format!("/toolkits/{plugin}"), None)?;
        let name = text(&toolkit, &["name"]).unwrap_or_else(|| plugin.to_string());
        if toolkit["no_auth"] == true {
            return Ok(json!({
                "status":"connected", "noAuth":true,
                "message":format!("{name} needs no sign-in and is ready to use")
            }));
        }
        if !additional {
            let active = self.connected_accounts()?.into_iter().find(|account| {
                account_toolkit(account).as_deref() == Some(&slug_of(plugin))
                    && account_status(account) == "ACTIVE"
            });
            if let Some(account) = active {
                return Ok(json!({
                    "status":"connected", "accountId":text(&account, &["id"]),
                    "message":format!("{name} is already connected")
                }));
            }
        }
        let (url, account_id, link) = self.sign_in_link(plugin, &toolkit, &name)?;
        let mut result = json!({
            "status":"pending", "url":url, "accountId":account_id,
            "expiresAt":link["expires_at"], "message":"Finish signing in in the browser"
        });
        if let Some(bot_id) = bot_id {
            self.mark_card(bot_id);
            let message = self.add_card(
                bot_id,
                json!({"kind":"connect", "plugin":plugin, "url":url, "status":"pending",
                       "accountId":account_id}),
            )?;
            // A second account on purpose keeps the card of the first one.
            if !additional {
                self.replace_older_cards(&message);
            }
            if let Some(account_id) = &account_id {
                self.db.set_meta(
                    &format!("composio_card_{account_id}"),
                    &open_card(message.id),
                )?;
            }
            result["messageId"] = json!(message.id);
            result["message"] = json!("Connect card shown");
        }
        Ok(result)
    }

    /// A new hosted sign-in: its URL, the pending account and Composio's answer.
    fn sign_in_link(
        &self,
        plugin: &str,
        toolkit: &Value,
        name: &str,
    ) -> Result<(String, Option<String>, Value), ApiError> {
        let config_id = self.auth_config(plugin, toolkit, name)?;
        let link = self.composio(
            "POST",
            "/connected_accounts/link",
            Some(&json!({"auth_config_id":config_id, "user_id":self.installation_user_id()})),
        )?;
        let url = text(&link, &["redirect_url", "redirectUrl"])
            .filter(|url| url.starts_with("https://"))
            .ok_or_else(|| {
                ApiError::upstream("no_sign_in_link", "Composio returned no sign-in link")
            })?;
        let account_id = text(&link, &["connected_account_id", "connectedAccountId"]);
        Ok((url, account_id, link))
    }

    /// The newest connect card of a plugin that still waits for the sign-in, in any chat.
    pub(crate) fn open_connect_card(&self, plugin: &str) -> Option<Message> {
        self.db
            .meta_with_prefix("composio_card_")
            .into_iter()
            .filter_map(|(_, value)| self.db.message(read_open_card(&value)?.0))
            .filter(|message| {
                message
                    .card
                    .as_ref()
                    .is_some_and(|card| card["plugin"] == plugin && card["status"] == "pending")
            })
            .max_by_key(|message| message.id)
    }

    /// Finishes the connect cards whose sign-in ended, also when no window is there to ask
    /// (a reload, a closed app, a sign-in that took long).
    pub fn watch_connect_cards(self: &Arc<Self>) {
        let mut open = Vec::new();
        for (key, value) in self.db.meta_with_prefix("composio_card_") {
            if read_open_card(&value)
                .and_then(|(id, _)| self.db.message(id))
                .is_some()
            {
                open.push(key["composio_card_".len()..].to_string());
            } else {
                self.db.set_meta(&key, "").report("forget a connect card");
            }
        }
        if open.is_empty() {
            return;
        }
        let Ok(accounts) = self.connected_accounts() else {
            return; // the next round asks again
        };
        for account in accounts {
            let Some(id) = text(&account, &["id"]).filter(|id| open.contains(id)) else {
                continue;
            };
            let status = card_status(&account_status(&account));
            if status != "pending" {
                self.finish_connect_card(&id, status);
            }
        }
    }

    /// A new sign-in link on a failed connect card: the old one cannot be used again.
    pub fn renew_connect_card(
        self: &Arc<Self>,
        bot_id: &str,
        message_id: i64,
    ) -> Result<Message, ApiError> {
        let failed = || {
            self.db
                .message(message_id)
                .filter(|message| message.bot_id == bot_id)
                .filter(|message| {
                    message.card.as_ref().is_some_and(|card| {
                        card["kind"] == "connect"
                            && card["status"] == "failed"
                            && card["manual"] != true
                    })
                })
        };
        let refused = || {
            ApiError::conflict(
                "connect_card_not_failed",
                "This card has no failed sign-in to repeat",
            )
        };
        let plugin = failed()
            .and_then(|message| text(message.card.as_ref()?, &["plugin"]))
            .ok_or_else(refused)?;
        safe_slug(&plugin)?;
        let toolkit = self.composio("GET", &format!("/toolkits/{plugin}"), None)?;
        let name = text(&toolkit, &["name"]).unwrap_or_else(|| plugin.clone());
        let (url, account_id, _) = self.sign_in_link(&plugin, &toolkit, &name)?;
        let _once = self
            .card_ops
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut message = failed().ok_or_else(refused)?; // another window was faster
        if let Some(card) = message.card.as_mut() {
            card["status"] = json!("pending");
            card["url"] = json!(url);
            card["accountId"] = json!(account_id);
            self.db
                .set_card(message.id, card)
                .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        }
        if let Some(account_id) = &account_id {
            self.db
                .set_meta(
                    &format!("composio_card_{account_id}"),
                    &open_card(message.id),
                )
                .map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        }
        self.push_message(&message);
        Ok(message)
    }

    /// Reuses an enabled auth config of this toolkit (Composio-managed first, then the
    /// installation's own app), else creates a Composio-managed one.
    fn auth_config(&self, plugin: &str, toolkit: &Value, name: &str) -> Result<String, ApiError> {
        let configs = self.composio(
            "GET",
            &format!("/auth_configs?toolkit_slug={plugin}&limit=200"),
            None,
        )?;
        let usable: Vec<Value> = items(&configs)
            .into_iter()
            .filter(|config| {
                text(&config["toolkit"], &["slug"])
                    .is_none_or(|slug| slug_of(&slug) == slug_of(plugin))
                    && text(config, &["status"]).is_none_or(|status| status == "ENABLED")
            })
            .collect();
        let chosen = usable
            .iter()
            .find(|config| config["is_composio_managed"] == true)
            .or_else(|| usable.first());
        if let Some(id) = chosen.and_then(|config| text(config, &["id", "nanoid"])) {
            return Ok(id);
        }
        let managed = toolkit["composio_managed_auth_schemes"]
            .as_array()
            .is_some_and(|schemes| !schemes.is_empty());
        if !managed {
            return Err(ApiError::bad(
                "plugin_needs_own_app",
                format!(
                    "{name} needs its own app at the provider. Create an auth config for it in the Composio dashboard, then connect again."
                ),
            ));
        }
        let config = self.composio(
            "POST",
            "/auth_configs",
            Some(&json!({
                "toolkit":{"slug":plugin},
                "auth_config":{"type":"use_composio_managed_auth", "credentials":{}}
            })),
        )?;
        text(&config["auth_config"], &["id", "nanoid"])
            .or_else(|| text(&config, &["id", "nanoid"]))
            .ok_or_else(|| {
                ApiError::upstream(
                    "composio_unreachable",
                    "Composio returned no auth config id",
                )
            })
    }

    #[cfg(test)]
    pub fn plugin_status(
        self: &Arc<Self>,
        plugin: &str,
        account_id: Option<&str>,
    ) -> Result<Value, ApiError> {
        self.plugin_status_of(plugin, account_id, None)
    }

    /// Polled by the app after the browser sign-in: `connected`, `pending`, `failed` or `none`.
    pub fn plugin_status_of(
        self: &Arc<Self>,
        plugin: &str,
        account_id: Option<&str>,
        kind: Option<&str>,
    ) -> Result<Value, ApiError> {
        // An account is always one of the app, also when an own server has the app's name.
        let kind = if account_id.is_some() {
            Some("app")
        } else {
            kind
        };
        if let Some(server) = self.own_server(plugin, kind)? {
            return Ok(json!({"connectionStatus":self.mcp_status(&server)}));
        }
        safe_slug(plugin)?;
        let accounts = self.connected_accounts()?;
        let own: Vec<&Value> = accounts
            .iter()
            .filter(|account| account_toolkit(account).as_deref() == Some(&slug_of(plugin)))
            .collect();
        let Some(account_id) = account_id else {
            let statuses: Vec<String> = own.iter().map(|account| account_status(account)).collect();
            let status = if statuses.iter().any(|s| s == "ACTIVE") {
                "connected"
            } else if statuses
                .iter()
                .any(|s| s == "INITIATED" || s == "INITIALIZING")
            {
                "pending"
            } else {
                "none"
            };
            let active = statuses.iter().filter(|s| *s == "ACTIVE").count();
            return Ok(json!({"connectionStatus":status, "accounts":active}));
        };
        safe_slug(account_id)?;
        let account = own
            .into_iter()
            .find(|account| text(account, &["id"]).as_deref() == Some(account_id))
            .ok_or_else(|| "Connected account not found for this installation".to_string())?;
        let raw = account_status(account);
        let status = card_status(&raw);
        if status != "pending" {
            self.finish_connect_card(account_id, status);
        }
        Ok(json!({
            "connectionStatus":status, "accountStatus":raw,
            "statusReason":account["status_reason"], "account":public_account(account)
        }))
    }

    /// Marks the chat's connect card as connected or failed once the sign-in finished.
    fn finish_connect_card(self: &Arc<Self>, account_id: &str, status: &str) {
        // Two windows polling at once: only the first one finds the card still open.
        let _once = self
            .card_ops
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = format!("composio_card_{account_id}");
        let Some((id, linked_at)) = self.db.meta(&key).and_then(|value| read_open_card(&value))
        else {
            return;
        };
        self.db.set_meta(&key, "").report("update a connect card");
        if let Some(mut message) = self.db.message(id) {
            if let Some(card) = message.card.as_mut() {
                if card["status"] == "replaced" {
                    // Its link ran out: the newer card is the one that counts.
                    if status != "connected" {
                        return;
                    }
                    // The user signed in with the older link: the newer card has nothing to ask.
                    self.close_newer_connect_card(card["replacedBy"].as_i64());
                }
                card["status"] = json!(status);
                self.db
                    .set_card(message.id, card)
                    .report("update a connect card");
            }
            self.push_message(&message);
            // Connected: the Orbi that asked carries on by itself, without a chat bubble. A key
            // left over from days ago only closes its card: that task is long done or dropped.
            if status == "connected"
                && crate::db::now() - linked_at.unwrap_or(message.created_at) < CARD_WAKE_MS
                && self.db.bot(&message.bot_id).is_some()
                && let Some(plugin) = message
                    .card
                    .as_ref()
                    .and_then(|card| text(card, &["plugin"]))
            {
                let label = plugin_label(&plugin);
                let text = format!(
                    "{label} ist jetzt verbunden. Prüfe die neue Verbindung zuerst mit genau einem harmlosen Lese-Aufruf von {label} (`botctl plugin run`). Sag {} danach in einem kurzen Satz, ob sie funktioniert („{label} ist verbunden und funktioniert.“) oder was nicht stimmt. Mach dann mit der ursprünglichen Aufgabe weiter.",
                    self.user().dat()
                );
                let wake = self
                    .db
                    .add_message(&message.bot_id, "event", &text, None, false, Some("queued"))
                    .and_then(|wake| {
                        self.db.inherit_outside(wake.id, message.id)?;
                        self.db.mark_card_answer(wake.id)
                    });
                if let Some(wake) = wake.report("queue the connect continuation") {
                    self.enqueue(wake);
                }
            }
        }
    }

    /// Hides the open card that took the place of one whose sign-in went through after all.
    fn close_newer_connect_card(&self, mut newer: Option<i64>) {
        while let Some(mut message) = newer.and_then(|id| self.db.message(id)) {
            let Some(card) = message.card.as_mut() else {
                return;
            };
            if card["status"] == "pending" {
                card["status"] = json!("replaced");
                self.db
                    .set_card(message.id, card)
                    .report("close a connect card");
                self.push_message(&message);
                return;
            }
            // Cards only point to newer ones, so this ends.
            newer = card["replacedBy"].as_i64().filter(|id| *id > message.id);
        }
    }

    /// Disconnects the given accounts of one plugin, or all of them.
    pub fn disconnect_plugin_accounts(
        self: &Arc<Self>,
        plugin: &str,
        ids: Option<&[String]>,
    ) -> Result<Value, ApiError> {
        safe_slug(plugin)?;
        let accounts = self.connected_accounts()?;
        let targets: Vec<String> = accounts
            .iter()
            .filter(|account| account_toolkit(account).as_deref() == Some(&slug_of(plugin)))
            .filter_map(|account| text(account, &["id"]))
            .filter(|id| ids.is_none_or(|ids| ids.contains(id)))
            .collect();
        if let Some(ids) = ids
            && ids.iter().any(|id| !targets.contains(id))
        {
            return Err(ApiError::bad(
                "account_not_found",
                "Connected account not found for this plugin",
            ));
        }
        let mut removed = Vec::new();
        let mut failed = Vec::new();
        for id in targets {
            match self.composio("DELETE", &format!("/connected_accounts/{id}"), None) {
                Ok(_) => {
                    // Composio no longer lists it, so nothing else would end its open card.
                    self.finish_connect_card(&id, "failed");
                    removed.push(id);
                }
                Err(_) => failed.push(id),
            }
        }
        Ok(json!({"ok":failed.is_empty(), "removed":removed, "failedIds":failed}))
    }

    pub fn disconnect_plugin(self: &Arc<Self>, account_id: &str) -> Result<Value, ApiError> {
        safe_slug(account_id)?;
        let account = self
            .connected_accounts()?
            .into_iter()
            .find(|account| {
                text(account, &["id", "connected_account_id"]).as_deref() == Some(account_id)
            })
            .ok_or_else(|| "Connected account not found for this installation".to_string())?;
        let id = text(&account, &["id", "connected_account_id"]).expect("matched id");
        self.composio("DELETE", &format!("/connected_accounts/{id}"), None)?;
        self.finish_connect_card(&id, "failed");
        Ok(json!({"ok":true}))
    }

    pub fn plugin_risk(&self, bot_id: &str, tool: &str, arguments: &Value) -> Risk {
        let wrapped = if tool.starts_with("mcp__") {
            tool.to_string()
        } else {
            format!("mcp__composio__{tool}")
        };
        let risk = crate::approvals::classify_tool(&wrapped, arguments);
        let card = format!("{wrapped} {}", self.vault.mask(&arguments.to_string()));
        tighten_risk(risk, &self.db.approval_rules(), bot_id, &card, arguments)
    }

    pub fn plugin_draft(
        &self,
        tool: &str,
        arguments: &Value,
        account: Option<&str>,
        risk: &Risk,
    ) -> Draft {
        let wrapped = if tool.starts_with("mcp__") {
            tool.to_string()
        } else {
            format!("mcp__composio__{tool}")
        };
        let mut draft = Draft::from_tool(&wrapped, arguments, risk);
        let (plugin, bare_tool) = split_tool(tool);
        if let Some(delivery) = draft.delivery.as_mut() {
            delivery["plugin"] = json!(plugin);
            delivery["tool"] = json!(bare_tool);
            delivery["connectedAccountId"] = json!(account);
            delivery["arguments"] = arguments.clone();
        }
        draft
    }

    pub fn execute_plugin(
        &self,
        tool: &str,
        arguments: &Value,
        account: Option<&str>,
    ) -> Result<Value, ApiError> {
        self.call_plugin(tool, arguments, account)
            .map_err(|failed| failed.error)
    }

    /// Like [`Self::execute_plugin`] for a tool that sends: a call that broke off after it was out
    /// may have sent the message, and the usual "try again" would send it twice.
    fn send_by_plugin(
        &self,
        tool: &str,
        arguments: &Value,
        account: Option<&str>,
    ) -> Result<Value, ApiError> {
        self.call_plugin(tool, arguments, account)
            .map_err(|failed| {
                if !failed.unclear {
                    let mut error = failed.error;
                    // The key was fine (that is `composio_key_rejected`): what was refused is
                    // this message, so the card points at the recipients and the account.
                    if error.code == "composio_refused" {
                        error = ApiError::upstream("send_refused", error.error);
                    }
                    return error;
                }
                warn!("plugins", "A send broke off: {}", failed.error.error);
                ApiError::timeout("send_unclear", crate::outbound::UNCLEAR)
            })
    }

    /// Never from a mailbox nobody named: an error, when this call sends a mail, names no account
    /// and several mailboxes could send it. The Orbi says which one, or asks.
    pub(crate) fn mailbox_is_clear(
        &self,
        tool: &str,
        account: Option<&str>,
        risk: &Risk,
    ) -> Result<(), ApiError> {
        if let (None, Risk::Ask { reason, .. }, ("composio", bare)) =
            (account, risk, split_tool(tool))
            && *reason == crate::approvals::RiskReason::Message
        {
            self.one_mailbox_for_tool(bare)?;
        }
        Ok(())
    }

    /// The plugin call of an Orbi. After a message, a post or a payment broke off, "try again"
    /// would do it twice: the Orbi learns that it may have gone through.
    pub fn run_plugin(
        &self,
        tool: &str,
        arguments: &Value,
        account: Option<&str>,
        risk: &Risk,
    ) -> Result<Value, ApiError> {
        use crate::approvals::RiskReason::{Message, Money, Publish};
        self.mailbox_is_clear(tool, account, risk)?;
        self.call_plugin(tool, arguments, account)
            .map_err(|failed| {
                let (code, text) = match risk {
                    Risk::Ask {
                        reason: Message | Publish,
                        ..
                    } if failed.unclear => ("send_unclear", self.unclear_send()),
                    Risk::Ask { reason: Money, .. } if failed.unclear => {
                        ("run_unclear", RUN_UNCLEAR.to_string())
                    }
                    _ => return failed.error,
                };
                warn!("plugins", "A plugin call broke off: {}", failed.error.error);
                ApiError::timeout(code, text)
            })
    }

    fn call_plugin(
        &self,
        tool: &str,
        arguments: &Value,
        account: Option<&str>,
    ) -> Result<Value, CallFailed> {
        let (plugin, bare_tool) = split_tool(tool);
        // Also for an own MCP server that points at Composio.
        // The plugin "Composio Search" only reads; its tools share the prefix.
        let tool_name = bare_tool.to_lowercase();
        refuse_wrapper(
            tool_name.starts_with("composio_") && !tool_name.starts_with("composio_search_"),
        )?;
        let result = if plugin == "composio" {
            self.execute_composio(bare_tool, arguments, account)?
        } else {
            let server = self
                .db
                .mcp_server(plugin)
                .ok_or_else(|| format!("MCP server {plugin} not found"))?;
            let result = self.mcp_call(
                &server,
                "tools/call",
                json!({"name":bare_tool, "arguments":arguments}),
            )?;
            if result["isError"] == true {
                let message = result["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find_map(|item| text(item, &["text"]))
                    .unwrap_or_else(|| "MCP tool failed".into());
                return Err(
                    ApiError::upstream("mcp_tool_failed", self.vault.mask(&message)).into(),
                );
            }
            result
        };
        Ok(self.vault.mask_json(&result))
    }

    /// The toolkit of a Composio tool and the connected account a call runs with: the named
    /// one, else the first active account of that toolkit.
    fn composio_account(
        &self,
        tool: &str,
        account: Option<&str>,
    ) -> Result<(String, Option<Value>), ApiError> {
        safe_slug(tool)?;
        let detail = self.composio("GET", &format!("/tools/{tool}"), None)?;
        let toolkit = text(&detail["toolkit"], &["slug"])
            .or_else(|| text(&detail, &["toolkit_slug", "toolkitSlug"]))
            .unwrap_or_default();
        refuse_wrapper(toolkit.eq_ignore_ascii_case("composio"))?;
        let accounts = self
            .connected_accounts()?
            .into_iter()
            .filter(|value| text(value, &["status"]).is_none_or(|status| status == "ACTIVE"))
            .collect::<Vec<_>>();
        let chosen = match account {
            Some(id) => Some(
                accounts
                    .into_iter()
                    .find(|value| {
                        text(value, &["id", "connected_account_id"]).as_deref() == Some(id)
                    })
                    .ok_or_else(|| {
                        "This connected account does not belong to the installation".to_string()
                    })?,
            ),
            None if toolkit.is_empty() => None,
            None => accounts.into_iter().find(|value| {
                text(value, &["toolkit_slug", "toolkitSlug"])
                    .or_else(|| text(&value["toolkit"], &["slug"]))
                    .is_none_or(|slug| slug == toolkit)
            }),
        };
        Ok((toolkit, chosen))
    }

    /// The account a plugin call would use now, as its id and its name (ADR 34: a batch item is
    /// bound to it). `None` for a tool that needs none. A tool that needs one and has none is an
    /// error: nothing could say where it goes.
    pub fn pin_account(
        &self,
        tool: &str,
        account: Option<&str>,
    ) -> Result<Option<(String, String)>, ApiError> {
        let (plugin, bare_tool) = split_tool(tool);
        if plugin != "composio" {
            return Ok(None);
        }
        let (toolkit, chosen) = self.composio_account(bare_tool, account)?;
        let id = chosen
            .as_ref()
            .and_then(|account| text(account, &["id", "connected_account_id"]));
        match (id, chosen) {
            (Some(id), Some(chosen)) => {
                let name = text(&chosen, &["alias", "word_id"]).unwrap_or_else(|| id.clone());
                Ok(Some((id, format!("{toolkit} · {name}"))))
            }
            _ if toolkit.is_empty() => Ok(None),
            _ => Err(ApiError::upstream(
                "account_not_found",
                "No connected account for this tool",
            )),
        }
    }

    fn execute_composio(
        &self,
        tool: &str,
        arguments: &Value,
        account: Option<&str>,
    ) -> Result<Value, CallFailed> {
        safe_slug(tool)?;
        let (_, chosen) = self.composio_account(tool, account)?;
        let account_id = chosen
            .as_ref()
            .and_then(|account| text(account, &["id", "connected_account_id"]));
        if account.is_some() && account_id.is_none() {
            return Err(ApiError::upstream(
                "account_not_found",
                "Connected account is unavailable",
            )
            .into());
        }
        let body = Self::composio_execution_body(
            &self.installation_user_id(),
            account_id.as_deref(),
            arguments,
        );
        let key = self.composio_key()?;
        self.composio_call(&key, "POST", &format!("/tools/execute/{tool}"), Some(&body))
    }

    fn composio_execution_body(
        user_id: &str,
        account_id: Option<&str>,
        arguments: &Value,
    ) -> Value {
        let mut body = json!({"user_id":user_id, "arguments":arguments});
        if let Some(account_id) = account_id {
            body["connected_account_id"] = json!(account_id);
        }
        body
    }

    /// The tool a delivery really calls: an own MCP server's, else Composio's, however its
    /// plugin and tool are spelled. What is pinned and what is sent both ask here.
    pub(crate) fn delivery_call(&self, delivery: &Value) -> Result<String, ApiError> {
        let plugin = text(delivery, &["plugin"]).unwrap_or_else(|| "composio".into());
        let tool = text(delivery, &["tool"])
            .ok_or_else(|| ApiError::upstream("no_sender", "Draft has no tool"))?;
        let (namespace, bare_tool) = split_tool(&tool);
        Ok(
            if plugin == "composio" || self.db.mcp_server(&plugin).is_none() {
                if tool.starts_with("mcp__") {
                    bare_tool.to_string()
                } else {
                    tool
                }
            } else {
                let bare_tool = if namespace == plugin {
                    bare_tool
                } else {
                    &tool
                };
                format!("mcp__{plugin}__{bare_tool}")
            },
        )
    }

    /// The draft with the way it will go out written into it: the send tool and the account.
    fn pin_delivery(&self, draft: &Draft) -> Result<(Draft, Option<String>), ApiError> {
        let mut pinned = match &draft.sender {
            Some(_) => self.with_mailbox(draft)?,
            None => draft.clone(),
        };
        let mut delivery = match &pinned.delivery {
            Some(delivery) => delivery.clone(),
            None => self.mail_delivery(draft)?,
        };
        let named = text(&delivery, &["connectedAccountId", "connected_account_id"]);
        let account = self.pin_account(&self.delivery_call(&delivery)?, named.as_deref())?;
        if account.is_none() && named.is_some() {
            return Err(ApiError::upstream(
                "account_not_found",
                "The chosen account cannot be named",
            ));
        }
        if let Some((id, _)) = &account {
            delivery["connectedAccountId"] = json!(id);
        }
        pinned.delivery = Some(delivery);
        Ok((pinned, account.map(|(_, name)| name)))
    }

    fn execute_delivery(&self, bot_id: &str, draft: &Draft) -> Result<Value, ApiError> {
        let draft = &self.with_mailbox(draft)?;
        // An email draft without a named plugin action goes out through the connected mail
        // account, built only from the fields the card shows.
        let fallback;
        let delivery = match draft.delivery.as_ref() {
            Some(delivery) => delivery,
            None => {
                fallback = self.mail_delivery(draft)?;
                &fallback
            }
        };
        if !crate::outbound::delivery_sends_message(delivery) {
            return Err(ApiError::upstream(
                "no_sender",
                "This draft's delivery is not a message or post tool",
            ));
        }
        let tool = self.delivery_call(delivery)?;
        let account = text(delivery, &["connectedAccountId", "connected_account_id"]);
        if draft.attachments.is_empty() {
            let result = self.send_by_plugin(&tool, &delivery["arguments"], account.as_deref())?;
            return delivered(&tool, result);
        }
        // The files are put into the tool's own file argument now, never from the Orbi's input.
        if tool.starts_with("mcp__") {
            return Err(unsupported_attachments());
        }
        let mut arguments = delivery["arguments"].clone();
        self.attach_files(bot_id, &tool, draft, &mut arguments)?;
        let result = self.send_by_plugin(&tool, &arguments, account.as_deref())?;
        delivered(&tool, result)
    }

    /// The send action of the connected mail account (Outlook first, then Gmail) for an email
    /// draft that named none. Every argument comes from a field of the card.
    fn mail_delivery(&self, draft: &Draft) -> Result<Value, ApiError> {
        let none =
            || ApiError::upstream("no_sender", "No connected mail account can send this draft");
        if !draft.channel.to_lowercase().contains("mail") {
            // A mail account would not help here.
            return Err(ApiError::upstream(
                "no_sender",
                format!(
                    "No connected plugin can send this {} draft yet",
                    draft.channel
                ),
            ));
        }
        // Without a Composio key no account can send: that is "no sender", not a setup error.
        let accounts = match self.connected_accounts() {
            Ok(accounts) => accounts,
            Err(error) if composio_needs_setup(&error) => return Err(none()),
            Err(error) => return Err(error),
        };
        let active: Vec<String> = accounts
            .iter()
            .filter(|account| account_status(account) == "ACTIVE")
            .filter_map(account_toolkit)
            .collect();
        let toolkit = ["outlook", "gmail"]
            .into_iter()
            .find(|slug| active.iter().any(|active| active == slug))
            .ok_or_else(none)?;
        Ok(mail_delivery_for(toolkit, draft))
    }

    /// Uploads the draft's files to Composio and sets the tool's file argument to them.
    fn attach_files(
        &self,
        bot_id: &str,
        tool: &str,
        draft: &Draft,
        arguments: &mut Value,
    ) -> Result<(), ApiError> {
        safe_slug(tool)?;
        let detail = self.composio("GET", &format!("/tools/{tool}"), None)?;
        let schema = detail
            .get("input_parameters")
            .or_else(|| detail.get("inputParameters"))
            .unwrap_or(&Value::Null);
        let (name, slot) = file_argument(schema).ok_or_else(unsupported_attachments)?;
        if !slot.array && draft.attachments.len() > 1 {
            return Err(ApiError::bad(
                "draft_attachments_unsupported",
                "Diese Aktion kann nur eine Datei senden",
            ));
        }
        let toolkit = text(&detail["toolkit"], &["slug"])
            .or_else(|| text(&detail, &["toolkit_slug", "toolkitSlug"]))
            .unwrap_or_else(|| tool.split('_').next().unwrap_or_default().to_string())
            .to_lowercase();
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(120))
            .build()
            .map_err(|error| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
        // All of them are checked before the first one leaves the server.
        for file in &draft.attachments {
            self.uploaded_file(bot_id, file)?;
        }
        let mut files = Vec::new();
        for file in &draft.attachments {
            let bytes = self.uploaded_file(bot_id, file)?;
            let request = json!({
                "toolkit_slug": toolkit,
                "tool_slug": tool,
                "filename": file.name,
                "mimetype": file.media_type,
                "md5": crate::md5::md5_hex(&bytes)
            });
            let upload = self.composio("POST", "/files/upload/request", Some(&request))?;
            let key = text(&upload, &["key"]);
            let url = text(&upload, &["new_presigned_url", "newPresignedUrl"]);
            let (Some(key), Some(url)) = (key, url) else {
                return Err(ApiError::upstream(
                    "draft_attachment_upload_failed",
                    "Composio gave no upload address for the file",
                ));
            };
            let mut put = client
                .put(url)
                .header("Content-Type", file.media_type.as_str());
            if upload["metadata"]["storage_backend"] == "azure_blob_storage" {
                put = put.header("x-ms-blob-type", "BlockBlob");
            }
            // The address is signed: an error text must not carry it.
            let sent = put.body(bytes).send().map_err(|error| {
                ApiError::upstream(
                    "draft_attachment_upload_failed",
                    format!("Uploading {} failed: {}", file.name, error.without_url()),
                )
            })?;
            if !sent.status().is_success() {
                return Err(ApiError::upstream(
                    "draft_attachment_upload_failed",
                    format!("Uploading {} failed: HTTP {}", file.name, sent.status()),
                ));
            }
            files.push(json!({"name": file.name, "mimetype": file.media_type, "s3key": key}));
        }
        if !arguments.is_object() {
            *arguments = json!({});
        }
        arguments[name] = if slot.array {
            json!(files)
        } else {
            files.remove(0)
        };
        Ok(())
    }

    /// The bytes of a draft's file as they were uploaded. The Orbi can write to the folder they
    /// lie in, so a file that changed since is refused: the card shows the old one. A file from
    /// before the sums were kept is checked by its size.
    fn uploaded_file(&self, bot_id: &str, file: &DraftFile) -> Result<Vec<u8>, ApiError> {
        let stored = crate::attachments::stored_name(&file.id, &file.name);
        let bytes = self.read_attachment(bot_id, &stored).map_err(|_| {
            ApiError::not_found(
                "draft_attachment_missing",
                format!("The file {} is no longer stored", file.name),
            )
        })?;
        let same = match self.db.attachment_sha1(&file.id) {
            Some(sha1) => sha1 == crate::attachments::sha1_hex(&bytes),
            None => file.size == bytes.len() as i64,
        };
        if !same {
            return Err(ApiError::conflict(
                "draft_attachment_changed",
                format!("The file {} was changed after it was attached", file.name),
            ));
        }
        Ok(bytes)
    }

    pub fn add_mcp_server(&self, value: &Value) -> Result<McpServer, ApiError> {
        let name = value["name"].as_str().map(str::trim).unwrap_or("");
        // `mcp__<name>__<tool>` is read up to the first "__" (`split_tool`), and "composio" is
        // Composio itself: such a server could never be called.
        if name.is_empty()
            || name.contains("__")
            || name.ends_with('_')
            || name.eq_ignore_ascii_case("composio")
            || !name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
        {
            return Err(ApiError::bad(
                "mcp_name_invalid",
                "MCP name needs letters, digits, dashes or single underscores, no underscore at the end, and cannot be \"composio\"",
            ));
        }
        if self.db.mcp_server(name).is_some() {
            return Err(ApiError::conflict(
                "name_taken",
                "An MCP server with this name already exists",
            ));
        }
        let kind = value["kind"].as_str().unwrap_or("https");
        if kind == "command" {
            self.refuse_command_server()?;
        }
        let url = value["url"].as_str().unwrap_or("").trim();
        let command = value["command"].as_str().unwrap_or("").trim();
        match kind {
            "https" if !url.starts_with("https://") => {
                return Err(ApiError::bad(
                    "https_required",
                    "Remote MCP servers require an HTTPS URL",
                ));
            }
            "command" if command.is_empty() => {
                return Err(ApiError::bad("command_required", "A command is required"));
            }
            "https" | "command" => {}
            _ => return Err("MCP kind must be https or command".into()),
        }
        let args = value["args"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(String::from)
            .collect();
        let headers = if value["headers"].is_null() {
            json!([])
        } else {
            value["headers"].clone()
        };
        if !headers.is_array() {
            return Err("headers must be an array of secret references".into());
        }
        for header in headers.as_array().expect("checked array") {
            let name = text(header, &["name"]).unwrap_or_default();
            let secret = text(header, &["secret"]).unwrap_or_default();
            if name.is_empty()
                || secret.is_empty()
                || self.db.vault_entry_by_name(&secret).is_none()
            {
                return Err(ApiError::bad(
                    "header_invalid",
                    "Every header needs a valid name and vault secret",
                ));
            }
        }
        let server = McpServer {
            id: crate::short_id(),
            name: name.into(),
            kind: kind.into(),
            url: if kind == "https" {
                url.into()
            } else {
                String::new()
            },
            command: if kind == "command" {
                command.into()
            } else {
                String::new()
            },
            args,
            headers,
            created_at: crate::db::now(),
        };
        self.db.put_mcp_server(&server)?;
        Ok(server)
    }

    pub fn delete_mcp_server(&self, id: &str) -> Result<Value, ApiError> {
        if !self.db.delete_mcp_server(id)? {
            return Err(ApiError::not_found("not_found", "MCP server not found"));
        }
        Ok(json!({"ok":true}))
    }

    fn mcp_call(
        &self,
        server: &McpServer,
        method: &str,
        params: Value,
    ) -> Result<Value, CallFailed> {
        match server.kind.as_str() {
            "https" => self.mcp_https(server, method, params),
            "command" => self.mcp_command(server, method, params),
            _ => Err("Invalid MCP server kind".into()),
        }
    }

    fn mcp_https(
        &self,
        server: &McpServer,
        method: &str,
        params: Value,
    ) -> Result<Value, CallFailed> {
        // Only the call itself can leave open whether it ran.
        let before = |failed: CallFailed| CallFailed::from(failed.error);
        let (_, session) = self
            .mcp_http_request(
                server,
                "initialize",
                json!({
                    "protocolVersion":"2025-03-26",
                    "capabilities":{},
                    "clientInfo":{"name":"orbitbotd", "version":"0.1.0"}
                }),
                Some(1),
                None,
            )
            .map_err(before)?;
        // A server that hands out a session id at `initialize` wants it on every later request.
        let session = session.as_deref();
        self.mcp_http_request(
            server,
            "notifications/initialized",
            json!({}),
            None,
            session,
        )
        .map_err(before)?;
        self.mcp_http_request(server, method, params, Some(2), session)
            .map(|(value, _)| value)
    }

    /// One JSON-RPC request: the answer and the `Mcp-Session-Id` the server sent along.
    fn mcp_http_request(
        &self,
        server: &McpServer,
        method: &str,
        params: Value,
        id: Option<u64>,
        session: Option<&str>,
    ) -> Result<(Value, Option<String>), CallFailed> {
        let mut request = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(45))
            // Vault values go only to the URL named here, never where a redirect points.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|error| error.to_string())?
            .post(&server.url)
            .header("accept", "application/json, text/event-stream")
            .header("content-type", "application/json");
        for header in server.headers.as_array().into_iter().flatten() {
            let name = text(header, &["name"]).unwrap_or_default();
            let secret = text(header, &["secret"]).unwrap_or_default();
            let field = text(header, &["field"]).unwrap_or_else(|| "value".into());
            let value = self.vault.value_by_name(&self.db, &secret, &field)?;
            request = request.header(&name, value);
        }
        if let Some(session) = session {
            request = request.header("mcp-session-id", session);
        }
        let mut body = json!({"jsonrpc":"2.0", "method":method, "params":params});
        // A notification has no `id` at all: strict servers refuse `"id":null`.
        if let Some(id) = id {
            body["id"] = json!(id);
        }
        let response = request.json(&body).send().map_err(|error| {
            // The address may hold the key of the server: it stays out of the message.
            let unclear = !error.is_connect();
            let timeout = error.is_timeout();
            let message = self.vault.mask(&error.without_url().to_string());
            CallFailed {
                unclear,
                error: if timeout {
                    ApiError::timeout("upstream_timeout", message)
                } else {
                    ApiError::upstream("mcp_failed", message)
                },
            }
        })?;
        let status = response.status();
        let session = response
            .headers()
            .get("mcp-session-id")
            .and_then(|value| value.to_str().ok())
            .map(String::from);
        let text = response.text().map_err(|error| CallFailed {
            unclear: true,
            error: ApiError::upstream(
                "mcp_failed",
                self.vault.mask(&error.without_url().to_string()),
            ),
        })?;
        if !status.is_success() {
            return Err(CallFailed {
                // A server error may come after the message went out.
                unclear: status.is_server_error() || status.as_u16() == 408,
                error: ApiError::upstream(
                    "mcp_failed",
                    self.vault.mask(&format!("MCP HTTP {status}: {text}")),
                ),
            });
        }
        let Some(id) = id else {
            return Ok((json!({}), session));
        };
        match parse_mcp_response(&text, id) {
            Some(Ok(value)) => Ok((value, session)),
            Some(Err(error)) => Err(self.masked(error).into()),
            // The server took the request and never said what became of it.
            None => Err(CallFailed {
                unclear: true,
                error: ApiError::upstream("mcp_failed", "Invalid MCP JSON-RPC response"),
            }),
        }
    }

    /// The error with every vault value masked: an MCP server may echo what it was sent.
    fn masked(&self, mut error: ApiError) -> ApiError {
        error.error = self.vault.mask(&error.error);
        error
    }

    /// A command server is a program with the rights of this server. In Docker and on a server of its
    /// own it runs away from the user's files; straight on a Mac it would run next to them, without
    /// any sandbox. Refused where it is added and where it is started, because a database from an
    /// earlier kind of server may hold one.
    fn refuse_command_server(&self) -> Result<(), ApiError> {
        if self.on_mac() {
            return Err(self.missing(crate::on_mac::Missing::CommandServers));
        }
        Ok(())
    }

    /// `connected`, or `none` for a stored server that cannot be used here. It stays in the list, so
    /// the user can remove it.
    fn mcp_status(&self, server: &McpServer) -> &'static str {
        if server.kind == "command" && self.on_mac() {
            "none"
        } else {
            "connected"
        }
    }

    fn mcp_command(
        &self,
        server: &McpServer,
        method: &str,
        params: Value,
    ) -> Result<Value, CallFailed> {
        self.refuse_command_server()?;
        let mut child = mcp_process(server)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| ApiError::upstream("mcp_failed", format!("MCP command: {error}")))?;
        let mut input = child.stdin.take().expect("piped stdin");
        let requests = [
            json!({"jsonrpc":"2.0", "id":1, "method":"initialize", "params":{
                "protocolVersion":"2025-03-26", "capabilities":{},
                "clientInfo":{"name":"orbitbotd", "version":"0.1.0"}
            }}),
            json!({"jsonrpc":"2.0", "method":"notifications/initialized", "params":{}}),
            json!({"jsonrpc":"2.0", "id":2, "method":method, "params":params}),
        ];
        // A server that never reads its input would block this write for good if it ran here,
        // before the timeout starts. The thread ends when the process is killed below.
        // Over stdio the end of the input tells the server to stop, and some then drop the call they
        // are working on: the input stays open until the answer is there (`hold`).
        let (hold, held) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            for value in requests {
                if writeln!(input, "{value}").is_err() {
                    break;
                }
            }
            let _ = held.recv();
        });
        let output = child.stdout.take().expect("piped stdout");
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut ready = false;
            let result = BufReader::new(output)
                .lines()
                .map_while(Result::ok)
                .find_map(|line| {
                    ready |= matches!(mcp_reply(&line, 1), Some(Ok(_)));
                    mcp_reply(&line, 2)
                });
            let _ = tx.send((ready, result));
        });
        let answer = rx.recv_timeout(MCP_COMMAND_TIMEOUT);
        // A server that ended after it was ready may have run the call before.
        let unclear = !matches!(&answer, Ok((false, _) | (_, Some(_))));
        let result = answer
            .map_err(|_| ApiError::timeout("upstream_timeout", "MCP command timed out"))
            .and_then(|(_, result)| {
                result.unwrap_or_else(|| {
                    Err(ApiError::upstream(
                        "mcp_failed",
                        "MCP command returned no result",
                    ))
                })
            });
        // A starter like `npx` runs the server as a child of its own: all of them end.
        crate::computer::kill_group(&mut child);
        drop(hold);
        result
            .map(|value| self.vault.mask_json(&value))
            .map_err(|error| CallFailed {
                error: self.masked(error),
                unclear,
            })
    }
}

const RUN_UNCLEAR: &str = "Unklar, ob ausgeführt. Tu es nicht noch einmal, sieh erst nach.";

/// A plugin call that failed.
#[derive(Debug)]
struct CallFailed {
    error: ApiError,
    /// The call was out when it broke off: the tool may have done its work all the same.
    unclear: bool,
}

impl<E: Into<ApiError>> From<E> for CallFailed {
    fn from(error: E) -> Self {
        Self {
            error: error.into(),
            unclear: false,
        }
    }
}

/// Composio answers HTTP 200 also when the service refused the action: `successful` says so. A
/// message counts as sent only when it does not say no. (`result` is masked already.)
fn delivered(tool: &str, result: Value) -> Result<Value, ApiError> {
    if tool.starts_with("mcp__") || result["successful"] != false {
        return Ok(result);
    }
    let reason = match &result["error"] {
        Value::Null => "ohne Grund".to_string(),
        Value::String(reason) => reason.clone(),
        other => other.to_string(),
    };
    Err(ApiError::upstream(
        "send_refused",
        format!("Nicht gesendet, der Dienst hat abgelehnt: {reason}"),
    ))
}

/// The request already filters by `user_ids`. Composio is phasing out `user_id` in responses,
/// so an account without it stays; one that names a different user is dropped.
fn own_accounts(value: &Value, user_id: &str) -> Vec<Value> {
    items(value)
        .into_iter()
        .filter(|account| {
            text(account, &["user_id", "userId"]).is_none_or(|owner| owner == user_id)
        })
        .collect()
}

#[derive(Default, serde::Deserialize)]
pub struct PluginFilter {
    pub q: Option<String>,
    pub category: Option<String>,
    #[serde(default, deserialize_with = "flag")]
    pub connected: bool,
    pub limit: Option<u32>,
    pub cursor: Option<String>,
    /// The whole store in one list (the app's Plugins page); `known` answers from disk.
    #[serde(default, deserialize_with = "flag")]
    pub all: bool,
    #[serde(default, deserialize_with = "flag")]
    pub known: bool,
}

fn flag<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    let value = <Option<String> as serde::Deserialize>::deserialize(deserializer)?;
    Ok(matches!(value.as_deref(), Some("1" | "true" | "yes")))
}

/// Lower-case toolkit slug, the key for accounts and Orbi access.
/// The plugin's slug with a capital first letter, for texts the Orbi reads.
fn plugin_label(slug: &str) -> String {
    let mut chars = slug.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn slug_of(plugin: &str) -> String {
    plugin.trim().to_lowercase()
}

pub(crate) fn account_toolkit(account: &Value) -> Option<String> {
    text(&account["toolkit"], &["slug"])
        .or_else(|| text(account, &["toolkit_slug", "toolkitSlug"]))
        .map(|slug| slug_of(&slug))
}

/// What a Composio account status means for its connect card.
fn card_status(raw: &str) -> &'static str {
    match raw {
        "ACTIVE" => "connected",
        "INITIATED" | "INITIALIZING" => "pending",
        _ => "failed",
    }
}

pub(crate) fn account_status(account: &Value) -> String {
    text(account, &["status"]).unwrap_or_else(|| "ACTIVE".into())
}

/// What the app may show about an account: no tokens or connection state.
fn public_account(account: &Value) -> Value {
    json!({
        "id":text(account, &["id"]),
        "status":account_status(account),
        "alias":account["alias"],
        "wordId":account["word_id"],
        "statusReason":account["status_reason"],
        "createdAt":account["created_at"]
    })
}

/// The same with the toolkit, for the list of all accounts.
fn public_account_of(account: &Value) -> Value {
    let mut public = public_account(account);
    public["toolkit"] = json!(account_toolkit(account));
    public
}

/// A store entry: Composio toolkit plus this installation's connection status.
fn toolkit_entry(toolkit: &Value, accounts: &[Value]) -> Value {
    let slug = text(toolkit, &["slug"]).unwrap_or_default();
    let name = text(toolkit, &["name", "label"]).unwrap_or_else(|| slug.clone());
    let description = text(&toolkit["meta"], &["description"])
        .or_else(|| text(toolkit, &["description"]))
        .unwrap_or_default();
    let own: Vec<String> = accounts
        .iter()
        .filter(|account| account_toolkit(account).as_deref() == Some(&slug_of(&slug)))
        .map(account_status)
        .collect();
    let active = own.iter().filter(|status| *status == "ACTIVE").count();
    let status = if active > 0 {
        "connected"
    } else if own.iter().any(|s| s == "INITIATED" || s == "INITIALIZING") {
        "pending"
    } else {
        "none"
    };
    let managed = toolkit["composio_managed_auth_schemes"]
        .as_array()
        .is_some_and(|schemes| !schemes.is_empty());
    json!({
        "slug":slug, "name":name, "description":description, "kind":"composio",
        "category":category(&slug, &name, &description, &toolkit["meta"]["categories"]),
        "logoUrl":text(&toolkit["meta"], &["logo"]).or_else(|| text(toolkit, &["logo"])),
        "connectionStatus":status, "accounts":active,
        "noAuth":toolkit["no_auth"] == true,
        "managedAuth":managed || toolkit["no_auth"] == true,
        "authGuideUrl":toolkit["auth_guide_url"],
        "toolsCount":toolkit["meta"]["tools_count"]
    })
}

/// The fields `toolkit_entry` reads; the rest of a toolkit is not worth storing.
fn trimmed_toolkit(toolkit: &Value) -> Value {
    let mut kept = json!({"meta":{}});
    for key in [
        "slug",
        "name",
        "label",
        "description",
        "logo",
        "no_auth",
        "auth_guide_url",
        "composio_managed_auth_schemes",
    ] {
        if !toolkit[key].is_null() {
            kept[key] = toolkit[key].clone();
        }
    }
    for key in ["description", "logo", "tools_count", "categories"] {
        if !toolkit["meta"][key].is_null() {
            kept["meta"][key] = toolkit["meta"][key].clone();
        }
    }
    kept
}

/// Connected first, then the important apps in their order, then everything else.
fn store_rank(entry: &Value) -> (u8, usize) {
    let slug = entry["slug"].as_str().unwrap_or_default();
    let important = IMPORTANT
        .iter()
        .position(|name| *name == slug)
        .unwrap_or(IMPORTANT.len());
    (
        u8::from(entry["connectionStatus"] != "connected"),
        important,
    )
}

/// Up to this many tools a list shows whole, as Composio sends them.
const WHOLE_TOOLS: usize = 20;
/// Up to this many tools a list also says what each input is for.
const HINTED_TOOLS: usize = 200;

/// A tool of a long list: slug, what it does and its inputs in one line (`*` marks a required
/// one), so that the list can be searched line by line.
fn short_tool(tool: &Value, hints: bool) -> Value {
    let schema = tool
        .get("input_parameters")
        .or_else(|| tool.get("inputParameters"))
        .unwrap_or(&Value::Null);
    let inputs: Vec<String> = schema["properties"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, field)| {
            let hint = text(field, &["description"])
                .filter(|_| hints)
                .map_or(String::new(), |hint| {
                    format!(" ({})", shortened(&hint, 120))
                });
            format!("{}: {}{hint}", marked(schema, name), input_type(field))
        })
        .collect();
    json!({
        "slug":text(tool, &["slug", "name"]),
        "description":shortened(&text(tool, &["description"]).unwrap_or_default(), 200),
        "input":inputs.join("; ")
    })
}

/// The name of an input, with `*` when it is required.
fn marked(schema: &Value, name: &str) -> String {
    let required = schema["required"]
        .as_array()
        .is_some_and(|names| names.iter().any(|required| required == name));
    format!("{name}{}", if required { "*" } else { "" })
}

/// The type of an input in a few words: "string", "array of string", "object {id*, name}".
fn input_type(field: &Value) -> String {
    let variant = ["anyOf", "oneOf", "allOf"]
        .iter()
        .filter_map(|key| field[*key].as_array())
        .flatten()
        .find(|variant| variant["type"] != "null");
    if let Some(variant) = variant {
        return input_type(variant);
    }
    let kind = field["type"]
        .as_str()
        .or_else(|| {
            let kinds = field["type"].as_array()?;
            kinds
                .iter()
                .filter_map(Value::as_str)
                .find(|kind| *kind != "null")
        })
        .unwrap_or("any");
    if kind == "array" && field["items"].is_object() {
        return format!("array of {}", input_type(&field["items"]));
    }
    match field["properties"].as_object() {
        Some(inner) if !inner.is_empty() => {
            let names: Vec<_> = inner.keys().map(|name| marked(field, name)).collect();
            format!("{kind} {{{}}}", names.join(", "))
        }
        _ => kind.to_string(),
    }
}

fn shortened(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

fn matches_query(plugin: &Value, query: &str) -> bool {
    ["slug", "name", "description"].iter().any(|key| {
        plugin[*key]
            .as_str()
            .is_some_and(|v| v.to_lowercase().contains(query))
    })
}

/// The risk with the user's "Erst fragen" rules for plugin tools. A risk that asks nobody by
/// itself (a calendar read) is no reason to skip them: the rule's reason joins its own.
fn tighten_risk(
    risk: Risk,
    rules: &[ApprovalRule],
    bot_id: &str,
    card: &str,
    arguments: &Value,
) -> Risk {
    if crate::approvals::asks_by_default(&risk) {
        return risk;
    }
    let own = crate::approvals::risk_reasons(&risk);
    // Only what holds for this Orbi: "Immer erlauben" for another one lifts nothing here.
    let mut rules = rules.to_vec();
    rules.retain(|rule| rule.bot_id.as_deref().is_none_or(|bot| bot == bot_id));
    let Some(rule) = rules.iter().find(|rule| {
        rule.mode == "ask"
            && !crate::runner::lifted(rule, &rules)
            && match rule.contains.as_deref().filter(|text| !text.is_empty()) {
                Some(text) => crate::app_rules::names_app(card, text),
                // A rule for a whole reason ("Nachrichten senden") says nothing about a call
                // that has not got that reason, such as a plain read.
                None => RiskReason::parse(&rule.reason).is_some_and(|r| own.contains(&r)),
            }
    }) else {
        return risk;
    };
    let reason = RiskReason::parse(&rule.reason).unwrap_or(RiskReason::Permanent);
    let asked = Risk::Ask {
        reason,
        kind: "plugin".into(),
        text: card.into(),
        detail: Some(arguments.to_string()),
    };
    crate::approvals::merge([risk, asked])
}

/// The answer to `id` in the body of an MCP server: one JSON text or an event stream.
fn parse_mcp_response(text: &str, id: u64) -> Option<Result<Value, ApiError>> {
    mcp_reply(text, id).or_else(|| text.lines().find_map(|line| mcp_reply(line, id)))
}

/// The answer in one line of an MCP reply (plain JSON or an SSE `data:` line): `None` when the
/// line is no JSON-RPC answer to `id`, else its result or its error. An error without an id is
/// about a request the server could not even read.
fn mcp_reply(line: &str, id: u64) -> Option<Result<Value, ApiError>> {
    let candidate = line.strip_prefix("data:").unwrap_or(line).trim();
    if !candidate.starts_with('{') {
        return None;
    }
    let value = serde_json::from_str::<Value>(candidate).ok()?;
    let failed = !value["error"].is_null();
    if value["id"] != json!(id) && !(failed && value["id"].is_null()) {
        return None;
    }
    if failed {
        return Some(Err(ApiError::upstream(
            "mcp_failed",
            value["error"]["message"].as_str().unwrap_or("MCP error"),
        )));
    }
    Some(Ok(value["result"].clone()))
}

/// The Composio send action of a mail toolkit, its arguments filled from the card.
pub(crate) fn mail_delivery_for(toolkit: &str, draft: &Draft) -> Value {
    let subject = draft.subject.clone().unwrap_or_default();
    let (tool, mut arguments) = if toolkit == "gmail" {
        (
            "GMAIL_SEND_EMAIL",
            json!({
                "recipient_email": draft.recipients.first().cloned().unwrap_or_default(),
                "extra_recipients": draft.recipients.iter().skip(1).collect::<Vec<_>>(),
                "subject": subject,
                "body": draft.body,
            }),
        )
    } else {
        (
            "OUTLOOK_SEND_EMAIL",
            json!({"to": draft.recipients.join(", "), "subject": subject, "body": draft.body}),
        )
    };
    let (cc, bcc) = if toolkit == "gmail" {
        ("cc", "bcc")
    } else {
        ("cc_emails", "bcc_emails")
    };
    if !draft.cc.is_empty() {
        arguments[cc] = json!(draft.cc);
    }
    if !draft.bcc.is_empty() {
        arguments[bcc] = json!(draft.bcc);
    }
    json!({"plugin": "composio", "tool": tool, "arguments": arguments})
}

fn unsupported_attachments() -> ApiError {
    ApiError::bad(
        "draft_attachments_unsupported",
        "Diese Aktion kann keine Anhänge senden",
    )
}

/// What a tool's file argument takes.
struct FileSlot {
    array: bool,
}

/// The argument of a Composio tool schema that takes uploaded files: the property that is
/// `file_uploadable`, directly, in an `anyOf`/`oneOf` or as the items of a list.
fn file_argument(schema: &Value) -> Option<(String, FileSlot)> {
    fn kinds(schema: &Value, array: bool, found: &mut (bool, bool)) {
        if schema["file_uploadable"] == true {
            if array {
                found.1 = true;
            } else {
                found.0 = true;
            }
        }
        if schema["type"] == "array" || schema["items"].is_object() {
            kinds(&schema["items"], true, found);
        }
        for key in ["anyOf", "oneOf", "allOf"] {
            for variant in schema[key].as_array().into_iter().flatten() {
                kinds(variant, array, found);
            }
        }
    }
    schema["properties"]
        .as_object()?
        .iter()
        .find_map(|(name, property)| {
            let mut found = (false, false);
            kinds(property, false, &mut found);
            (found.0 || found.1).then(|| (name.clone(), FileSlot { array: found.1 }))
        })
}

/// What a failed Composio call is for the caller: our key is wrong (502, the user fixes it in the
/// vault), the toolkit is unknown (404), Composio is slow or down (502, 504), or the request was
/// refused for another reason (400).
fn composio_failure(status: reqwest::StatusCode, message: String) -> ApiError {
    match status.as_u16() {
        401 | 403 => ApiError::upstream("composio_key_rejected", message),
        404 => ApiError::not_found("composio_not_found", message),
        429 => ApiError::upstream("upstream_rate_limited", message),
        408 | 504 => ApiError::timeout("upstream_timeout", message),
        500..=599 => ApiError::upstream("composio_unreachable", message),
        _ => ApiError::bad("composio_refused", message),
    }
}

pub(crate) fn composio_needs_setup(error: &ApiError) -> bool {
    matches!(error.code, "composio_key_missing" | "composio_key_rejected")
}

fn items(value: &Value) -> Vec<Value> {
    if let Some(items) = value.as_array() {
        return items.clone();
    }
    [
        "items",
        "data",
        "results",
        "toolkits",
        "tools",
        "connected_accounts",
    ]
    .iter()
    .find_map(|key| value[*key].as_array().cloned())
    .unwrap_or_default()
}

fn text(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| value[*key].as_str().map(String::from))
        .filter(|value| !value.is_empty())
}

fn safe_slug(slug: &str) -> Result<(), ApiError> {
    if !slug.is_empty()
        && slug
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-'))
    {
        Ok(())
    } else {
        Err("Invalid plugin or account id".into())
    }
}

fn split_tool(tool: &str) -> (&str, &str) {
    tool.strip_prefix("mcp__")
        .and_then(|tool| tool.split_once("__"))
        .unwrap_or(("composio", tool))
}

/// Composio is the plugin backend, not a plugin the user can connect.
fn hide_composio(plugins: &mut Vec<Value>) {
    plugins.retain(|plugin| {
        !plugin["slug"]
            .as_str()
            .is_some_and(|slug| slug.eq_ignore_ascii_case("composio"))
    });
}

/// How long a command-based MCP server may take to answer (also when it never reads its input).
#[cfg(not(test))]
const MCP_COMMAND_TIMEOUT: Duration = Duration::from_secs(45);
#[cfg(test)]
const MCP_COMMAND_TIMEOUT: Duration = Duration::from_secs(2);

/// A third-party command server never gets the login password or the vault key. It leads a process
/// group of its own, so what it starts can be ended with it (`kill_group`).
fn mcp_process(server: &McpServer) -> std::process::Command {
    use std::os::unix::process::CommandExt;
    let mut command = std::process::Command::new(&server.command);
    command
        .args(&server.args)
        .env_remove("AUTH_PASSWORD")
        .env_remove("ORBITBOT_VAULT_KEY")
        .process_group(0);
    command
}

/// Composio's own tools run other tools by name (`COMPOSIO_MULTI_EXECUTE_TOOL`), which would
/// hide the real one from the approval rules.
fn refuse_wrapper(is_wrapper: bool) -> Result<(), ApiError> {
    if is_wrapper {
        return Err(ApiError::bad(
            "composio_wrapper_refused",
            "Composio's own tools are refused; run the plugin's tool directly",
        ));
    }
    Ok(())
}

/// Well-known apps whose category is not told well by their words.
const CATEGORY_SLUGS: [(&str, &[&str]); 9] = [
    (
        "Nachrichten",
        &[
            "gmail",
            "outlook",
            "slack",
            "microsoft_teams",
            "discord",
            "discordbot",
            "telegram",
            "whatsapp",
            "zoom",
            "googlemeet",
            "twilio",
        ],
    ),
    (
        "Planung",
        &[
            "googlecalendar",
            "googletasks",
            "calendly",
            "cal",
            "todoist",
            "ticktick",
            "asana",
            "trello",
            "clickup",
            "monday",
            "basecamp",
            "linear",
            "jira",
        ],
    ),
    (
        "Dateien",
        &[
            "googledrive",
            "dropbox",
            "one_drive",
            "box",
            "share_point",
            "icloud",
        ],
    ),
    (
        "Wissen",
        &[
            "notion",
            "confluence",
            "evernote",
            "googledocs",
            "googlesheets",
            "googleslides",
            "airtable",
            "coda",
        ],
    ),
    (
        "Entwicklung",
        &[
            "github",
            "gitlab",
            "bitbucket",
            "vercel",
            "supabase",
            "sentry",
        ],
    ),
    ("Design", &["figma", "canva", "miro"]),
    (
        "Musik",
        &["spotify", "apple_music", "soundcloud", "youtube"],
    ),
    (
        "Geschäft",
        &[
            "hubspot",
            "salesforce",
            "linkedin",
            "mailchimp",
            "shopify",
            "zendesk",
            "intercom",
        ],
    ),
    ("Finanzen", &["stripe", "paypal", "quickbooks", "xero"]),
];

/// Composio's category names (`meta.categories`), matched as whole words of the name, in this order.
const CATEGORY_COMPOSIO: [(&str, &[&str]); 9] = [
    ("Design", &["design"]),
    ("Musik", &["music"]),
    (
        "Finanzen",
        &[
            "finance",
            "financial",
            "accounting",
            "payment",
            "payments",
            "banking",
            "tax",
            "crypto",
        ],
    ),
    (
        "Entwicklung",
        &[
            "developer",
            "development",
            "devops",
            "databases",
            "database",
            "security",
        ],
    ),
    (
        "Nachrichten",
        &[
            "email",
            "communication",
            "chat",
            "messaging",
            "phone",
            "sms",
            "meetings",
        ],
    ),
    (
        "Planung",
        &[
            "calendar",
            "scheduling",
            "project",
            "task",
            "productivity",
            "booking",
            "events",
        ],
    ),
    ("Dateien", &["file", "files", "storage"]),
    (
        "Wissen",
        &[
            "documents",
            "document",
            "notes",
            "knowledge",
            "spreadsheets",
            "education",
            "research",
        ],
    ),
    (
        "Geschäft",
        &[
            "crm",
            "sales",
            "marketing",
            "commerce",
            "ecommerce",
            "support",
            "hr",
            "recruiting",
            "advertising",
            "social",
            "analytics",
        ],
    ),
];

/// Words that place a plugin by its name or description, checked in this order. Whole words
/// only (a plural counts), so "profile" is no file and "inbox" no box.
const CATEGORY_WORDS: [(&str, &[&str]); 9] = [
    (
        "Design",
        &["design", "figma", "canva", "miro", "adobe", "sketch"],
    ),
    (
        "Musik",
        &[
            "music",
            "spotify",
            "soundcloud",
            "deezer",
            "tidal",
            "podcast",
        ],
    ),
    (
        "Finanzen",
        &[
            "finance",
            "accounting",
            "invoice",
            "invoicing",
            "payment",
            "bank",
            "banking",
            "tax",
            "crypto",
            "billing",
        ],
    ),
    (
        "Nachrichten",
        &[
            "mail",
            "email",
            "message",
            "messaging",
            "chat",
            "sms",
            "meeting",
        ],
    ),
    (
        "Entwicklung",
        &[
            "code",
            "developer",
            "database",
            "api",
            "server",
            "hosting",
            "deploy",
            "repository",
            "cloud",
            "devops",
        ],
    ),
    (
        "Planung",
        &[
            "calendar",
            "task",
            "todo",
            "project",
            "schedule",
            "scheduling",
            "booking",
            "appointment",
            "event",
        ],
    ),
    ("Dateien", &["file", "storage", "drive"]),
    (
        "Wissen",
        &[
            "note",
            "wiki",
            "knowledge",
            "document",
            "docs",
            "spreadsheet",
            "research",
            "learning",
        ],
    ),
    (
        "Geschäft",
        &[
            "crm",
            "sales",
            "marketing",
            "lead",
            "customer",
            "support",
            "shop",
            "store",
            "ecommerce",
            "recruiting",
            "hr",
            "advertising",
            "seo",
            "social",
        ],
    ),
];

/// The store category: a well-known app by its slug, else Composio's own categories, else words
/// of the name, then of the description. What none of these knows is "Weitere".
fn category(slug: &str, name: &str, description: &str, composio: &Value) -> &'static str {
    if let Some((category, _)) = CATEGORY_SLUGS
        .iter()
        .find(|(_, slugs)| slugs.contains(&slug))
    {
        return category;
    }
    let named = composio
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| text(entry, &["name", "id", "slug"]))
        .collect::<Vec<_>>()
        .join(" ");
    by_words(&named, &CATEGORY_COMPOSIO)
        .or_else(|| by_words(&format!("{slug} {name}"), &CATEGORY_WORDS))
        .or_else(|| by_words(description, &CATEGORY_WORDS))
        .unwrap_or("Weitere")
}

fn by_words(text: &str, table: &[(&'static str, &[&str])]) -> Option<&'static str> {
    let text = text.to_lowercase();
    let words: std::collections::HashSet<&str> = text
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    table
        .iter()
        .find(|(_, wanted)| {
            wanted
                .iter()
                .any(|want| words.contains(want) || words.contains(format!("{want}s").as_str()))
        })
        .map(|(category, _)| *category)
}

/// A sign-in finished later than this after its link was made no longer wakes the Orbi.
const CARD_WAKE_MS: i64 = 24 * 60 * 60 * 1000;

/// The `composio_card_<account>` value: the card's message and when its sign-in link was made.
fn open_card(message_id: i64) -> String {
    format!("{message_id} {}", crate::db::now())
}

/// Older versions saved the message id alone; then the card's own age counts.
fn read_open_card(value: &str) -> Option<(i64, Option<i64>)> {
    let (id, linked_at) = value.split_once(' ').unwrap_or((value, ""));
    Some((id.parse().ok()?, linked_at.parse().ok()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_finished_connect_card_wakes_the_orbi_once_without_a_bubble() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true);
        let card =
            json!({"kind":"connect", "plugin":"gmail", "status":"pending", "accountId":"ca_1"});
        let message = app
            .db
            .add_message(&bot.id, "bot", "", Some(&card), false, None)
            .unwrap();
        app.db
            .set_meta("composio_card_ca_1", &message.id.to_string())
            .unwrap();
        // Two windows report the finished sign-in; a failed one never wakes anybody.
        app.finish_connect_card("ca_1", "connected");
        app.finish_connect_card("ca_1", "connected");
        let wakes = |app: &Arc<App>| {
            app.db
                .messages_page(&bot.id, None, 50, None)
                .into_iter()
                .filter(|m| m.role == "event")
                .collect::<Vec<_>>()
        };
        let events = wakes(&app);
        assert_eq!(events.len(), 1, "once per card");
        assert!(events[0].card_answer, "hidden like a card answer");
        assert!(events[0].text.starts_with("Gmail ist jetzt verbunden"));
        assert!(
            events[0].text.contains("harmlosen Lese-Aufruf"),
            "check first"
        );
        assert!(
            events[0].text.contains("in einem kurzen Satz"),
            "then say it"
        );
        assert!(!events[0].text.contains("{"), "no unfilled placeholder");
        assert_eq!(
            app.db.message(message.id).unwrap().card.unwrap()["status"],
            "connected"
        );

        let failed = app
            .db
            .add_message(&bot.id, "bot", "", Some(&card), false, None)
            .unwrap();
        app.db
            .set_meta("composio_card_ca_2", &failed.id.to_string())
            .unwrap();
        app.finish_connect_card("ca_2", "failed");
        assert_eq!(
            wakes(&app).len(),
            1,
            "an expired or failed sign-in does not wake"
        );
    }

    /// A stand-in for the few Composio routes a connect card uses; every account it links has the status in `status`.
    /// It refuses to delete an account while that is `INITIALIZING`.
    fn fake_connect(status: Arc<std::sync::Mutex<&'static str>>) -> String {
        use std::io::{BufRead, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let mut links = 0;
            let mut deleted: Vec<String> = Vec::new();
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let (mut line, mut length) = (String::new(), 0);
                while reader.read_line(&mut line).unwrap() > 2 {
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                    line.clear();
                }
                std::io::Read::read_exact(&mut reader, &mut vec![0; length]).unwrap();
                let mut code = 200;
                let body = if first.starts_with("POST /connected_accounts/link") {
                    links += 1;
                    json!({"redirect_url":format!("https://connect.test/{links}"), "connected_account_id":format!("ca_{links}")})
                } else if first.starts_with("GET /connected_accounts") {
                    let status = *status.lock().unwrap();
                    let items: Vec<Value> = (1..=links)
                        .map(|n| format!("ca_{n}"))
                        .filter(|id| !deleted.contains(id))
                        .map(|id| json!({"id":id, "toolkit":{"slug":"gmail"}, "status":status}))
                        .collect();
                    json!({"items":items})
                } else if let Some(path) = first.strip_prefix("DELETE /connected_accounts/") {
                    if *status.lock().unwrap() == "INITIALIZING" {
                        code = 500;
                    } else {
                        deleted.extend(path.split_whitespace().next().map(String::from));
                    }
                    json!({"success":code == 200})
                } else if first.starts_with("GET /auth_configs") {
                    json!({"items":[{"id":"ac_1", "toolkit":{"slug":"gmail"}, "status":"ENABLED"}]})
                } else {
                    json!({"slug":"gmail", "name":"Gmail"})
                }
                .to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {code} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        url
    }

    /// An app with a Composio key, talking to `fake_connect`.
    fn connect_app(status: Arc<std::sync::Mutex<&'static str>>) -> Arc<App> {
        let mut app = Arc::into_inner(crate::runner::test_app()).expect("the only owner");
        app.cfg.composio_url = fake_connect(status);
        app.vault
            .save(
                &app.db,
                None,
                "composio",
                "api_key",
                &json!({"value":"ak_test_12345"}),
            )
            .unwrap();
        Arc::new(app)
    }

    #[test]
    fn an_own_server_named_like_an_app_does_not_finish_the_sign_in_of_the_app() {
        let app = connect_app(Arc::new(std::sync::Mutex::new("INITIATED")));
        app.add_mcp_server(&json!({"name":"gmail", "url":"https://mcp.example.com"}))
            .unwrap();
        let account = app.connect_plugin(None, "gmail", false).unwrap()["accountId"].clone();
        let status = app.plugin_status("gmail", account.as_str()).unwrap();
        assert_eq!(status["connectionStatus"], "pending", "{status}");
        let own = app.plugin_status("gmail", None).unwrap();
        assert_eq!(own["connectionStatus"], "connected");
    }

    #[test]
    fn a_name_that_cannot_be_called_is_refused_for_an_own_server() {
        let app = crate::runner::test_app();
        let add = |name: &str| {
            app.add_mcp_server(&json!({"name":name, "url":"https://mcp.example.com"}))
                .map(|server| server.name)
                .map_err(|error| error.code)
        };
        for name in ["mein__server", "abc_", "Composio", "composio"] {
            assert_eq!(add(name), Err("mcp_name_invalid"), "{name}");
        }
        for name in ["mein_server", "_mein", "github", "composio-2"] {
            assert_eq!(add(name).as_deref(), Ok(name));
            let tool = format!("mcp__{name}___do_it");
            assert_eq!(split_tool(&tool), (name, "_do_it"));
        }
    }

    /// An app whose Composio answers `GET /tools?…` with `reply(request line)`.
    fn tools_app(reply: impl Fn(&str) -> Value + Send + 'static) -> Arc<App> {
        use std::io::{BufRead, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap() > 2 {
                    line.clear();
                }
                let body = reply(&first).to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let mut app = Arc::into_inner(crate::runner::test_app()).expect("the only owner");
        app.cfg.composio_url = url;
        app.vault
            .save(
                &app.db,
                None,
                "composio",
                "api_key",
                &json!({"value":"ak_test_12345"}),
            )
            .unwrap();
        Arc::new(app)
    }

    fn some_tools(prefix: &str, count: usize) -> Vec<Value> {
        (0..count)
            .map(|n| {
                json!({"slug":format!("{prefix}_{n}"), "description":"x".repeat(500),
                    "output_parameters":{"properties":{"data":{"type":"object"}}},
                    "input_parameters":{"required":["owner"], "properties":{
                        "owner":{"type":"string", "description":"Who owns it"},
                        "labels":{"anyOf":[{"type":"array", "items":{"type":"string"}}, {"type":"null"}]}
                    }}})
            })
            .collect()
    }

    #[test]
    fn an_orbi_sees_the_tools_of_every_page() {
        let app = tools_app(|request| {
            if request.contains("cursor=a%20b") {
                json!({"items":some_tools("SECOND", 10), "next_cursor":null})
            } else {
                json!({"items":some_tools("FIRST", 15), "next_cursor":"a b"})
            }
        });
        let tools = app.plugin_tools("github").unwrap();
        let tools = tools.as_array().unwrap();
        assert_eq!(tools.len(), 25);
        // A long list is short per tool: the name, what it does and what goes in.
        let last = &tools[24];
        assert_eq!(last["slug"], "SECOND_9");
        assert_eq!(
            last["input"],
            "labels: array of string; owner*: string (Who owns it)"
        );
        assert!(last["description"].as_str().unwrap().chars().count() <= 201);
        assert!(last.get("output_parameters").is_none(), "{last}");
        // The settings page shows the same tools.
        let actions = app.plugin_actions("github").unwrap();
        assert_eq!(actions["actions"].as_array().unwrap().len(), 25);
    }

    #[test]
    fn a_short_tool_list_stays_whole_and_a_cut_one_says_so() {
        let app = tools_app(|_| json!({"items":some_tools("ONLY", 3)}));
        assert_eq!(
            app.plugin_tools("small").unwrap(),
            json!(some_tools("ONLY", 3))
        );
        // Always another page: the list ends somewhere and says that tools are missing.
        let app = tools_app(|_| json!({"items":some_tools("MORE", 5), "next_cursor":"next"}));
        let tools = app.plugin_tools("endless").unwrap();
        let tools = tools.as_array().unwrap();
        assert_eq!(tools.len(), 51);
        assert!(
            tools[50]["note"].as_str().unwrap().contains("more tools"),
            "{}",
            tools[50]
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_connect_card_finishes_without_any_window_and_a_failed_one_gets_a_new_link() {
        // Composio is a blocking client, so the calls run where the server runs them: off the runtime.
        let steps = move || {
            let status = Arc::new(std::sync::Mutex::new("INITIATED"));
            let app = connect_app(status.clone());
            let bot = app.db.create_bot("Orbi", None, "none", None, None, true);
            let card = |id: i64| app.db.message(id).unwrap().card.unwrap();
            let wakes = || {
                app.db
                    .messages_page(&bot.id, None, 50, None)
                    .into_iter()
                    .filter(|m| m.role == "event")
                    .count()
            };
            let shown = app.connect_plugin(Some(&bot.id), "gmail", false).unwrap();
            let id = shown["messageId"].as_i64().unwrap();
            app.watch_connect_cards();
            assert_eq!(card(id)["status"], "pending", "not signed in yet");
            assert!(
                app.renew_connect_card(&bot.id, id).is_err(),
                "an open card keeps its link"
            );

            *status.lock().unwrap() = "EXPIRED";
            app.watch_connect_cards();
            assert_eq!(card(id)["status"], "failed");
            assert_eq!(wakes(), 0);

            *status.lock().unwrap() = "INITIATED";
            assert!(app.renew_connect_card("someone-else", id).is_err());
            let renewed = app.renew_connect_card(&bot.id, id).unwrap();
            assert_eq!(renewed.id, id);
            assert_eq!(card(id)["status"], "pending");
            assert_eq!(card(id)["accountId"], "ca_2");
            assert_eq!(card(id)["url"], "https://connect.test/2");

            *status.lock().unwrap() = "ACTIVE";
            app.watch_connect_cards();
            app.watch_connect_cards();
            assert_eq!(card(id)["status"], "connected");
            assert_eq!(wakes(), 1, "the Orbi carries on once");
        };
        tokio::task::spawn_blocking(steps).await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_connect_card_fails_when_its_account_is_disconnected() {
        let steps = move || {
            let status = Arc::new(std::sync::Mutex::new("INITIALIZING"));
            let app = connect_app(status.clone());
            let bot = app.db.create_bot("Orbi", None, "none", None, None, true);
            let shown = app.connect_plugin(Some(&bot.id), "gmail", false).unwrap();
            let id = shown["messageId"].as_i64().unwrap();
            let card = || app.db.message(id).unwrap().card.unwrap();
            let waits = |account: &str| {
                let key = format!("composio_card_{account}");
                app.db.meta(&key).is_some_and(|value| !value.is_empty())
            };
            let disconnect = |account: &str| {
                let ids = [account.to_string()];
                app.disconnect_plugin_accounts("gmail", Some(ids.as_slice()))
                    .unwrap()
            };

            // Composio refuses: the account is still there, and so is the sign-in.
            assert_eq!(disconnect("ca_1")["failedIds"], json!(["ca_1"]));
            assert!(app.disconnect_plugin("ca_1").is_err());
            assert_eq!(card()["status"], "pending");
            assert!(waits("ca_1"));

            *status.lock().unwrap() = "INITIATED";
            assert_eq!(disconnect("ca_1")["removed"], json!(["ca_1"]));
            assert_eq!(card()["status"], "failed");
            assert!(!waits("ca_1"), "nothing is left to ask Composio about");
            app.renew_connect_card(&bot.id, id).unwrap();
            assert_eq!(card()["accountId"], "ca_2");

            app.disconnect_plugin("ca_2").unwrap();
            assert_eq!(card()["status"], "failed");
            assert!(!waits("ca_2"));
            app.renew_connect_card(&bot.id, id).unwrap();
            let events = || {
                let messages = app.db.messages_page(&bot.id, None, 50, None);
                messages.iter().filter(|m| m.role == "event").count()
            };
            assert_eq!(events(), 0, "a disconnected account wakes nobody");

            // A sign-in that went through stays what it was.
            *status.lock().unwrap() = "ACTIVE";
            app.watch_connect_cards();
            assert_eq!(card()["status"], "connected");
            app.disconnect_plugin("ca_3").unwrap();
            assert_eq!(card()["status"], "connected");
        };
        tokio::task::spawn_blocking(steps).await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn asking_again_to_connect_a_plugin_leaves_one_open_card() {
        let steps = move || {
            let status = Arc::new(std::sync::Mutex::new("INITIATED"));
            let app = connect_app(status.clone());
            let bot = app.db.create_bot("Orbi", None, "none", None, None, true);
            let connect = |additional: bool| {
                let shown = app.connect_plugin(Some(&bot.id), "gmail", additional);
                shown.unwrap()["messageId"].as_i64().unwrap()
            };
            let state = |id: i64| app.db.message(id).unwrap().card.unwrap()["status"].clone();
            let (first, second) = (connect(false), connect(false));
            assert_eq!([state(first), state(second)], ["replaced", "pending"]);
            // A second account on purpose is a card of its own.
            let other = connect(true);
            assert_eq!([state(second), state(other)], ["pending", "pending"]);
            // The older link runs out: its card stays away.
            app.finish_connect_card("ca_1", "failed");
            assert_eq!([state(first), state(second)], ["replaced", "pending"]);

            // The user had the older sign-in open and finished that one: one card, and it is done.
            let bot = app.db.create_bot("Zwei", None, "none", None, None, false);
            let connect = || {
                let shown = app.connect_plugin(Some(&bot.id), "gmail", false).unwrap();
                let account = app.db.message(shown["messageId"].as_i64().unwrap());
                let account = account.unwrap();
                let id = account.card.unwrap()["accountId"]
                    .as_str()
                    .unwrap()
                    .to_string();
                (account.id, id)
            };
            let ((older, account), (newer, _)) = (connect(), connect());
            app.finish_connect_card(&account, "connected");
            assert_eq!([state(older), state(newer)], ["connected", "replaced"]);
        };
        tokio::task::spawn_blocking(steps).await.unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_leftover_connect_card_from_before_is_closed_without_waking_the_orbi() {
        let steps = move || {
            let status = Arc::new(std::sync::Mutex::new("INITIATED"));
            let app = connect_app(status.clone());
            let bot = app.db.create_bot("Orbi", None, "none", None, None, true);
            let wakes = || {
                app.db
                    .messages_page(&bot.id, None, 50, None)
                    .into_iter()
                    .filter(|m| m.role == "event")
                    .count()
            };
            let connect = || {
                app.connect_plugin(Some(&bot.id), "gmail", true).unwrap()["messageId"]
                    .as_i64()
                    .unwrap()
            };
            let age = |id: i64| {
                app.db
                    .conn()
                    .execute(
                        "UPDATE messages SET created_at = created_at - 21 * 86400000 WHERE id = ?1",
                        [id],
                    )
                    .unwrap();
            };
            let card = |id: i64| app.db.message(id).unwrap().card.unwrap();

            // Before the update only a window cleared the key, which held the card's id alone.
            let leftover = connect();
            age(leftover);
            app.db
                .set_meta("composio_card_ca_1", &leftover.to_string())
                .unwrap();
            *status.lock().unwrap() = "ACTIVE";
            app.watch_connect_cards();
            assert_eq!(card(leftover)["status"], "connected");
            assert_eq!(wakes(), 0, "an old task is not started again");
            assert_eq!(app.db.meta("composio_card_ca_1").as_deref(), Some(""));

            // An old card with a link from today is a sign-in of today.
            *status.lock().unwrap() = "EXPIRED";
            let old = connect();
            app.watch_connect_cards();
            age(old);
            *status.lock().unwrap() = "INITIATED";
            app.renew_connect_card(&bot.id, old).unwrap();
            *status.lock().unwrap() = "ACTIVE";
            app.watch_connect_cards();
            assert_eq!(card(old)["status"], "connected");
            assert_eq!(wakes(), 1);
        };
        tokio::task::spawn_blocking(steps).await.unwrap();
    }

    #[test]
    fn composio_wrapper_tools_are_refused() {
        use std::io::{BufRead, Write};
        // A stand-in that says every tool belongs to the toolkit "composio", counting requests.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (sender, requests) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap() > 2 {
                    line.clear();
                }
                let _ = sender.send(first);
                let body = r#"{"toolkit":{"slug":"Composio"},"items":[]}"#;
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let mut app = Arc::into_inner(crate::runner::test_app()).expect("the only owner");
        app.cfg.composio_url = url;
        app.vault
            .save(
                &app.db,
                None,
                "composio",
                "api_key",
                &json!({"value":"ak_test_12345"}),
            )
            .unwrap();
        for tool in [
            "COMPOSIO_MULTI_EXECUTE_TOOL",
            "composio_remote_bash_tool",
            "mcp__eigen__COMPOSIO_MULTI_EXECUTE_TOOL",
        ] {
            let error = app.execute_plugin(tool, &json!({}), None).unwrap_err();
            assert_eq!(error.code, "composio_wrapper_refused", "{tool}");
        }
        assert!(requests.try_recv().is_err(), "refused before any request");
        let error = app
            .execute_plugin("RUN_ANY_TOOL", &json!({}), None)
            .unwrap_err();
        assert_eq!(error.code, "composio_wrapper_refused");
        assert!(requests.iter().next().unwrap().starts_with("GET /tools/"));
        assert!(requests.try_recv().is_err(), "nothing was executed");
    }

    /// A fake Composio: serves the tool schema, the upload request, the signed address and the
    /// execution. Records every request as (request line, headers, body).
    fn fake_composio(
        schema: Value,
    ) -> (String, std::sync::mpsc::Receiver<(String, String, String)>) {
        use std::io::{BufRead, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let base = url.clone();
        let (sender, requests) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let (mut headers, mut length) = (String::new(), 0);
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                    headers.push_str(&line.to_lowercase());
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let first = first.trim().to_string();
                let _ = sender.send((
                    first.clone(),
                    headers,
                    String::from_utf8_lossy(&body).into_owned(),
                ));
                if first.contains("BREAKS_OFF_SEND") && first.starts_with("POST") {
                    continue; // the tool ran, the answer never comes
                }
                let status = if first.contains("GATEWAY_SEND") && first.starts_with("POST") {
                    "504 Gateway Timeout"
                } else if first.contains("INVALID_SEND") && first.starts_with("POST") {
                    "422 Unprocessable Entity"
                } else if first.contains("BAD_KEY_SEND") && first.starts_with("POST") {
                    "401 Unauthorized"
                } else {
                    "200 OK"
                };
                let reply = if first.starts_with("GET /tools/") {
                    schema.to_string()
                } else if first.starts_with("POST /files/upload/request") {
                    json!({"key": "s3/key1", "new_presigned_url": format!("{base}/put/key1"),
                        "metadata": {"storage_backend": "azure_blob_storage"}})
                    .to_string()
                } else if first.starts_with("GET /connected_accounts") {
                    json!({"items": []}).to_string()
                } else {
                    json!({"successful": true}).to_string()
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                );
            }
        });
        (url, requests)
    }

    #[test]
    fn a_send_composio_refused_is_about_the_message_not_the_key() {
        let (url, _requests) = fake_composio(json!({"toolkit": {"slug": "outlook"}}));
        let (app, bot, mut draft, dir) = attached_app(url);
        draft.attachments.clear();
        for (tool, code) in [
            ("OUTLOOK_INVALID_SEND_EMAIL", "send_refused"),
            ("OUTLOOK_BAD_KEY_SEND_EMAIL", "composio_key_rejected"),
        ] {
            draft.delivery.as_mut().unwrap()["tool"] = json!(tool);
            let error = app.execute_delivery(&bot, &draft).unwrap_err();
            assert_eq!(error.code, code, "{}", error.error);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_send_that_broke_off_is_unclear_and_never_try_again() {
        let (url, _requests) = fake_composio(json!({"toolkit": {"slug": "outlook"}}));
        let (app, bot, mut draft, dir) = attached_app(url);
        draft.attachments.clear();
        let mut send = |app: &App, tool: &str| {
            draft.delivery.as_mut().unwrap()["tool"] = json!(tool);
            app.execute_delivery(&bot, &draft).unwrap_err()
        };
        for tool in [
            "OUTLOOK_BREAKS_OFF_SEND_EMAIL",
            "OUTLOOK_GATEWAY_SEND_EMAIL",
        ] {
            let error = send(&app, tool);
            assert_eq!(error.code, "send_unclear", "{tool}: {}", error.error);
            assert!(error.error.contains("Gesendet-Ordner"), "{}", error.error);
            // Any other call of a plugin keeps its own error.
            let plain = app.execute_plugin(tool, &json!({}), None).unwrap_err();
            assert_ne!(plain.code, "send_unclear");
        }
        // Nobody answers at all: nothing went out, trying again is right.
        let mut app = app;
        app.cfg.composio_url = "http://127.0.0.1:1".into();
        assert_eq!(
            send(&app, "OUTLOOK_SEND_EMAIL").code,
            "composio_unreachable"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_draft_nobody_can_send_says_whether_a_mail_account_would_help() {
        let app = Arc::into_inner(crate::runner::test_app()).expect("sole owner");
        let reason = |channel: &str| {
            let draft = crate::outbound::Draft::from_request(
                &json!({"channel": channel, "recipients": ["Anna"], "body": "Hallo"}),
            )
            .unwrap();
            let error = app.mail_delivery(&draft).unwrap_err();
            assert_eq!(error.code, "no_sender");
            error.error
        };
        assert!(reason("email").contains("mail account"));
        let other = reason("WhatsApp");
        assert!(
            other.contains("WhatsApp") && !other.contains("mail account"),
            "{other}"
        );
    }

    /// The Orbi's own `plugin run`: after a message or a payment that broke off, its error must
    /// not read like "try again".
    #[test]
    fn a_plugin_run_that_broke_off_says_so_for_messages_and_money() {
        let (url, _requests) = fake_composio(json!({"toolkit": {"slug": "x"}}));
        let mut app = Arc::into_inner(crate::runner::test_app()).expect("the only owner");
        app.cfg.composio_url = url;
        app.vault
            .save(
                &app.db,
                None,
                "composio",
                "api_key",
                &json!({"value":"ak_test_12345"}),
            )
            .unwrap();
        let event = json!({"summary": "x", "attendees": ["a@example.invalid"]});
        for (tool, arguments, code) in [
            (
                "SLACK_BREAKS_OFF_SEND_MESSAGE",
                json!({"text": "x"}),
                "send_unclear",
            ),
            (
                "GOOGLECALENDAR_BREAKS_OFF_SEND_CREATE_EVENT",
                event,
                "send_unclear",
            ),
            (
                "STRIPE_BREAKS_OFF_SEND_PAYMENT",
                json!({"amount": 5}),
                "run_unclear",
            ),
            (
                "NOTION_BREAKS_OFF_SENDER",
                json!({}),
                "composio_unreachable",
            ),
        ] {
            let risk = app.plugin_risk("orbi", tool, &arguments);
            let error = app.run_plugin(tool, &arguments, None, &risk).unwrap_err();
            assert_eq!(error.code, code, "{tool}: {}", error.error);
            assert_eq!(
                error.error.contains("nicht noch einmal"),
                code != "composio_unreachable",
                "{}",
                error.error
            );
        }
        // Nobody answers at all: nothing went out.
        app.cfg.composio_url = "http://127.0.0.1:1".into();
        let risk = app.plugin_risk("orbi", "SLACK_SEND_MESSAGE", &json!({}));
        let error = app
            .run_plugin("SLACK_SEND_MESSAGE", &json!({}), None, &risk)
            .unwrap_err();
        assert_eq!(error.code, "composio_unreachable");
    }

    /// An event with guests becomes a draft card: it shows who is invited and to what, and
    /// "Senden" runs the tool with the same arguments.
    #[test]
    fn an_event_with_guests_is_a_draft_that_runs_unchanged() {
        let (url, requests) = fake_composio(json!({"toolkit": {"slug": "googlecalendar"}}));
        let (app, bot, _, dir) = attached_app(url);
        for guests in [
            json!(["a@example.invalid"]),
            json!([{"email": "a@example.invalid", "optional": true}]),
        ] {
            let arguments = json!({"summary": "Lernen", "start_datetime": "2026-12-26T15:00:00",
                "attendees": guests});
            let tool = "GOOGLECALENDAR_CREATE_EVENT";
            let risk = app.plugin_risk(&bot, tool, &arguments);
            let draft = app.plugin_draft(tool, &arguments, None, &risk);
            assert_eq!(draft.recipients, ["a@example.invalid"]);
            let card = draft.card("draft");
            let extra = card["extraArguments"].to_string();
            assert!(
                extra.contains("Lernen") && extra.contains("2026-12-26T15:00:00"),
                "{card}"
            );
            app.execute_delivery(&bot, &draft).unwrap();
            let sent = requests
                .try_iter()
                .find(|request| request.0.starts_with("POST /tools/execute/"))
                .unwrap();
            let sent: Value = serde_json::from_str(&sent.2).unwrap();
            assert_eq!(sent["arguments"], arguments);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    fn attached_app(url: String) -> (App, String, crate::outbound::Draft, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("orbitbot-files-{}", crate::short_id()));
        let mut app = Arc::into_inner(crate::runner::test_app_in(dir.clone())).expect("sole owner");
        app.cfg.composio_url = url;
        app.vault
            .save(
                &app.db,
                None,
                "composio",
                "api_key",
                &json!({"value":"ak_test_12345"}),
            )
            .unwrap();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let bytes = b"abc";
        let files = app.attachment_dir(&bot.id);
        crate::attachments::ensure_dir(&files).unwrap();
        crate::attachments::write_new(
            &files,
            &crate::attachments::stored_name("f1", "a.txt"),
            bytes,
        )
        .unwrap();
        app.db
            .add_attachment("f1", &bot.id, "a.txt", "text/plain", 3)
            .unwrap();
        let input = json!({"to": "a@example.invalid", "subject": "S", "body": "B"});
        let tool = "mcp__composio__OUTLOOK_SEND_EMAIL";
        let mut draft =
            Draft::from_tool(tool, &input, &crate::approvals::classify_tool(tool, &input));
        draft.attachments = app.draft_files(&bot.id, &["f1".to_string()]).unwrap();
        (app, bot.id, draft, dir)
    }

    #[test]
    fn sending_a_draft_uploads_its_files_and_fills_the_tools_file_argument() {
        let file = json!({"type": "object", "file_uploadable": true});
        let (url, requests) = fake_composio(json!({
            "toolkit": {"slug": "outlook"},
            "input_parameters": {"properties": {
                "to": {"type": "string"},
                "attachment": {"anyOf": [file.clone(), {"type": "array", "items": file}]}
            }}
        }));
        let (app, bot, draft, dir) = attached_app(url);
        app.execute_delivery(&bot, &draft).unwrap();
        let log: Vec<_> = requests.try_iter().collect();
        let find = |start: &str| log.iter().find(|r| r.0.starts_with(start)).unwrap();
        let upload: Value = serde_json::from_str(&find("POST /files/upload/request").2).unwrap();
        assert_eq!(upload["md5"], "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(upload["toolkit_slug"], "outlook");
        assert_eq!(upload["tool_slug"], "OUTLOOK_SEND_EMAIL");
        assert_eq!(upload["filename"], "a.txt");
        assert_eq!(upload["mimetype"], "text/plain");
        let put = find("PUT /put/key1");
        assert_eq!(put.2, "abc");
        assert!(put.1.contains("content-type: text/plain"), "{}", put.1);
        assert!(put.1.contains("x-ms-blob-type: blockblob"), "{}", put.1);
        assert!(
            !put.1.contains("x-api-key"),
            "the signed address needs no key"
        );
        let sent: Value =
            serde_json::from_str(&find("POST /tools/execute/OUTLOOK_SEND_EMAIL").2).unwrap();
        assert_eq!(
            sent["arguments"]["attachment"],
            json!([{"name": "a.txt", "mimetype": "text/plain", "s3key": "s3/key1"}])
        );
        assert_eq!(sent["arguments"]["to"], "a@example.invalid");
        // The card never listed the file argument as an extra argument.
        assert_eq!(draft.card("draft")["extraArguments"], json!([]));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The Orbi can write to its own attachments folder: only the bytes that were uploaded go out.
    #[test]
    fn a_file_changed_after_the_upload_is_never_sent() {
        let (url, requests) = fake_composio(json!({
            "toolkit": {"slug": "outlook"},
            "input_parameters": {"properties": {
                "attachment": {"type": "array", "items": {"type": "object", "file_uploadable": true}}
            }}
        }));
        let (app, bot, draft, dir) = attached_app(url);
        app.db
            .set_attachment_sha1("f1", &crate::attachments::sha1_hex(b"abc"));
        app.execute_delivery(&bot, &draft).unwrap();
        requests.try_iter().for_each(drop);
        let file = app
            .attachment_dir(&bot)
            .join(crate::attachments::stored_name("f1", "a.txt"));
        let refused = |bytes: &[u8]| {
            std::fs::write(&file, bytes).unwrap();
            let error = app.execute_delivery(&bot, &draft).unwrap_err();
            assert_eq!(
                (error.status.as_u16(), error.code),
                (409, "draft_attachment_changed")
            );
            let log: Vec<_> = requests.try_iter().map(|r| r.0).collect();
            assert!(
                log.iter()
                    .all(|line| !line.starts_with("POST ") && !line.starts_with("PUT ")),
                "{log:?}"
            );
        };
        refused(b"xyz");
        // A file from before the sums were kept: its size has to fit at least.
        app.db
            .conn()
            .execute("UPDATE attachments SET sha1 = NULL", [])
            .unwrap();
        refused(b"longer");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_mail_the_service_refused_is_not_sent() {
        use std::io::{BufRead, Read, Write};
        // Composio answers 200 for a refused action, too. The second try goes through.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let mut executions = 0;
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                }
                reader.read_exact(&mut vec![0; length]).unwrap();
                let reply = if first.starts_with("POST /tools/execute/") {
                    executions += 1;
                    match executions {
                        1 | 2 => json!({"data": {}, "successful": false,
                            "error": "ErrorAccessDenied: Access is denied"}),
                        _ => json!({"data": {}, "successful": true, "error": null}),
                    }
                } else {
                    json!({"toolkit": {"slug": "outlook"}, "items": []})
                }
                .to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                );
            }
        });
        let steps = move || {
            let (app, bot, mut draft, dir) = attached_app(url);
            draft.attachments.clear();
            let app = Arc::new(app);
            *app.outbound.write().unwrap() = Arc::new(PluginSender::new(&app));
            let error = app.execute_delivery(&bot, &draft).unwrap_err();
            assert_eq!(error.code, "send_refused");
            let card = app
                .db
                .add_message(&bot, "bot", "", Some(&draft.card("draft")), true, None)
                .unwrap();
            assert!(app.send_draft(card.id).is_err());
            let shown = app.db.message(card.id).unwrap().card.unwrap();
            assert_eq!(shown["status"], "error", "{shown}");
            assert!(
                shown["error"]
                    .as_str()
                    .unwrap()
                    .contains("Access is denied")
            );
            // The card can be sent again once the reason is gone.
            app.send_draft(card.id).unwrap();
            let shown = app.db.message(card.id).unwrap().card.unwrap();
            assert_eq!(shown["status"], "sent", "{shown}");
            let _ = std::fs::remove_dir_all(dir);
        };
        tokio::task::spawn_blocking(steps).await.unwrap();
    }

    #[test]
    fn an_account_is_shown_without_its_connection_state() {
        let account = json!({"id": "ca_1", "status": "ACTIVE", "user_id": "u",
            "toolkit": {"slug": "GMAIL"}, "alias": "privat", "word_id": "w",
            "state": {"val": {"oauth_token": "GEHEIM"}}, "data": {"access_token": "GEHEIM"}});
        let public = public_account_of(&account);
        assert_eq!(public["id"], "ca_1");
        assert_eq!(public["toolkit"], "gmail");
        assert!(!public.to_string().contains("GEHEIM"), "{public}");
    }

    #[test]
    fn an_mcp_server_that_is_away_does_not_show_its_address() {
        let app = crate::runner::test_app();
        // A port nobody listens on.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        app.db
            .put_mcp_server(&McpServer {
                id: "m1".into(),
                name: "zap".into(),
                kind: "https".into(),
                url: format!("http://127.0.0.1:{port}/s/GEHEIM/mcp?key=GEHEIM"),
                command: String::new(),
                args: vec![],
                headers: json!([]),
                created_at: 0,
            })
            .unwrap();
        let error = app
            .execute_plugin("mcp__zap__do", &json!({}), None)
            .unwrap_err();
        assert!(!error.error.contains("GEHEIM"), "{}", error.error);
    }

    #[test]
    fn a_single_file_argument_takes_one_file_and_refuses_more() {
        let (url, requests) = fake_composio(json!({
            "toolkit": {"slug": "outlook"},
            "input_parameters": {"properties": {
                "file": {"type": "object", "file_uploadable": true}
            }}
        }));
        let (app, bot, mut draft, dir) = attached_app(url);
        app.execute_delivery(&bot, &draft).unwrap();
        let sent = requests
            .try_iter()
            .find(|r| r.0.starts_with("POST /tools/execute/"))
            .unwrap();
        let sent: Value = serde_json::from_str(&sent.2).unwrap();
        assert_eq!(sent["arguments"]["file"]["s3key"], "s3/key1");
        draft.attachments.push(draft.attachments[0].clone());
        let error = app.execute_delivery(&bot, &draft).unwrap_err();
        assert_eq!(error.code, "draft_attachments_unsupported");
        // The app tells the two reasons of this code apart by this text (core/ui.js).
        assert_eq!(error.error, "Diese Aktion kann nur eine Datei senden");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_tool_without_a_file_argument_never_sends_the_message() {
        let (url, requests) = fake_composio(json!({
            "toolkit": {"slug": "outlook"},
            "input_parameters": {"properties": {"to": {"type": "string"}, "body": {"type": "string"}}}
        }));
        let (app, bot, draft, dir) = attached_app(url);
        let error = app.execute_delivery(&bot, &draft).unwrap_err();
        assert_eq!(error.code, "draft_attachments_unsupported");
        assert_eq!(error.error, "Diese Aktion kann keine Anhänge senden");
        let log: Vec<_> = requests.try_iter().map(|r| r.0).collect();
        assert!(
            log.iter()
                .all(|line| !line.contains("/tools/execute/") && !line.contains("/put/")),
            "{log:?}"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn file_arguments_are_found_in_the_tool_schema() {
        let file = json!({"type": "object", "file_uploadable": true});
        let found = |schema: Value| file_argument(&schema).map(|(name, slot)| (name, slot.array));
        assert_eq!(
            found(
                json!({"properties": {"a": {"type": "string"}, "b": {"type": "array", "items": file.clone()}}})
            ),
            Some(("b".into(), true))
        );
        assert_eq!(
            found(json!({"properties": {"a": {"oneOf": [file.clone()]}}})),
            Some(("a".into(), false))
        );
        assert_eq!(
            found(json!({"properties": {"a": {"type": "string"}}})),
            None
        );
        assert_eq!(found(json!({})), None);
    }

    #[test]
    fn a_plugin_draft_maps_the_arguments_the_tool_uses() {
        let app = crate::runner::test_app();
        let arguments = json!({"recipient_email":"a@example.invalid", "bcc_emails":["b@example.invalid"], "user_id":"me", "body":"B"});
        let risk = app.plugin_risk("bot", "GMAIL_SEND_EMAIL", &arguments);
        let draft = app.plugin_draft("GMAIL_SEND_EMAIL", &arguments, None, &risk);
        assert_eq!(draft.recipients, ["a@example.invalid"]);
        assert_eq!(draft.bcc, ["b@example.invalid"]);
        let delivery = draft.delivery.as_ref().unwrap();
        assert_eq!(delivery["arguments"], arguments);
        assert_eq!(delivery["argumentMap"]["recipients"], "recipient_email");
        assert_eq!(
            draft.card("draft")["extraArguments"],
            json!([{"name":"user_id", "value":"me"}])
        );
    }

    #[test]
    fn the_composio_toolkit_is_never_listed_as_a_plugin() {
        // Regression (MAINT-6).
        let mut plugins = vec![
            json!({"slug":"gmail"}),
            json!({"slug":"composio"}),
            json!({"slug":"Composio"}),
            json!({"slug":"composio_search"}),
        ];
        hide_composio(&mut plugins);
        let slugs: Vec<_> = plugins
            .iter()
            .map(|p| p["slug"].as_str().unwrap())
            .collect();
        assert_eq!(slugs, ["gmail", "composio_search"]);
    }

    #[test]
    fn mcp_command_servers_do_not_inherit_daemon_secrets() {
        // Regression (rust-security L3).
        let server = McpServer {
            id: "x".into(),
            name: "x".into(),
            kind: "command".into(),
            url: String::new(),
            command: "sh".into(),
            args: vec![],
            headers: json!({}),
            created_at: 0,
        };
        let removed: Vec<_> = mcp_process(&server)
            .get_envs()
            .filter(|(_, value)| value.is_none())
            .map(|(key, _)| key.to_string_lossy().into_owned())
            .collect();
        assert!(removed.contains(&"AUTH_PASSWORD".to_string()));
        assert!(removed.contains(&"ORBITBOT_VAULT_KEY".to_string()));
    }

    #[test]
    fn foreign_user_accounts_are_ignored() {
        let own = "orbitbot_own";
        let accounts = json!({"items":[
            {"id":"ca_own", "user_id":own},
            {"id":"ca_foreign", "user_id":"someone_else"},
            {"id":"ca_missing"}
        ]});
        let filtered = own_accounts(&accounts, own);
        let ids: Vec<_> = filtered.iter().map(|a| a["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["ca_own", "ca_missing"]);
    }

    #[test]
    fn store_entry_reports_connection_status() {
        let toolkit = json!({"slug":"gmail", "name":"Gmail",
            "meta":{"description":"Mail", "logo":"https://logo/gmail.svg", "tools_count":40},
            "composio_managed_auth_schemes":["OAUTH2"]});
        let accounts = [
            json!({"id":"ca_1", "toolkit":{"slug":"GMAIL"}, "status":"ACTIVE"}),
            json!({"id":"ca_2", "toolkit":{"slug":"gmail"}, "status":"INITIATED"}),
            json!({"id":"ca_3", "toolkit":{"slug":"slack"}, "status":"ACTIVE"}),
        ];
        let entry = toolkit_entry(&toolkit, &accounts);
        assert_eq!(entry["connectionStatus"], "connected");
        assert_eq!(entry["accounts"], 1);
        assert_eq!(entry["logoUrl"], "https://logo/gmail.svg");
        assert_eq!(entry["category"], "Nachrichten");
        assert_eq!(entry["managedAuth"], true);
        let pending = toolkit_entry(&toolkit, &accounts[1..2]);
        assert_eq!(pending["connectionStatus"], "pending");
        assert_eq!(toolkit_entry(&toolkit, &[])["connectionStatus"], "none");
    }

    #[test]
    fn categories_follow_figma() {
        let none = json!(null);
        let of = |slug: &str, name: &str, text: &str| category(slug, name, text, &none);
        assert_eq!(of("gmail", "Gmail", "Mails lesen"), "Nachrichten");
        assert_eq!(of("googlecalendar", "Google Calendar", ""), "Planung");
        assert_eq!(of("googledrive", "Google Drive", ""), "Dateien");
        assert_eq!(of("notion", "Notion", ""), "Wissen");
        assert_eq!(of("github", "GitHub", ""), "Entwicklung");
        assert_eq!(of("figma", "Figma", "Read files"), "Design");
        assert_eq!(of("spotify", "Spotify", ""), "Musik");
        assert_eq!(of("stripe", "Stripe", ""), "Finanzen");
        assert_eq!(of("hackernews", "Hacker News", "News"), "Weitere");
    }

    #[test]
    fn categories_read_whole_words_and_composios_own_names() {
        let none = json!(null);
        // Parts of longer words place nothing.
        for text in [
            "Your profile",
            "Barcode scanner",
            "Teamsync",
            "Mailbox",
            "Toolbox",
        ] {
            assert_eq!(category("x", "X", text, &none), "Weitere", "{text}");
        }
        assert_eq!(category("x", "X", "Handles your files", &none), "Dateien");
        let crm = json!([{"id":"crm","name":"CRM"}]);
        assert_eq!(category("x", "X", "Read files", &crm), "Geschäft");
        let devs = json!([{"id":"developer-tools","name":"Developer Tools"}]);
        assert_eq!(category("x", "X", "", &devs), "Entwicklung");
    }

    #[test]
    fn every_important_app_has_a_fixed_category() {
        for slug in IMPORTANT {
            assert!(
                CATEGORY_SLUGS
                    .iter()
                    .any(|(_, slugs)| slugs.contains(&slug)),
                "{slug} has no fixed category"
            );
        }
    }

    #[test]
    fn the_store_puts_connected_and_important_apps_first() {
        let entry = |slug: &str, status: &str| json!({"slug":slug, "connectionStatus":status});
        let mut list = [
            entry("zzz", "none"),
            entry("slack", "none"),
            entry("gmail", "none"),
            entry("aaa", "connected"),
        ];
        list.sort_by_key(store_rank);
        let order: Vec<&str> = list
            .iter()
            .filter_map(|item| item["slug"].as_str())
            .collect();
        assert_eq!(order, ["aaa", "gmail", "slack", "zzz"]);
    }

    #[test]
    fn query_values_are_encoded() {
        assert_eq!(
            crate::text::percent_encode("google drive&x=1"),
            "google%20drive%26x%3D1"
        );
    }

    #[test]
    fn ordinary_write_tool_is_free_without_an_ask_rule() {
        let arguments = json!({"title":"New page", "content":"Text"});
        let risk = crate::approvals::classify_tool("mcp__composio__NOTION_CREATE_PAGE", &arguments);
        let risk = tighten_risk(
            risk,
            &[],
            "bot",
            "mcp__composio__NOTION_CREATE_PAGE",
            &arguments,
        );
        assert_eq!(risk, Risk::Free);
    }

    #[test]
    fn an_ask_rule_without_a_text_holds_for_its_own_reason_only() {
        let app = crate::runner::test_app();
        let risk = |tool: &str| app.plugin_risk("bot", tool, &json!({"query": "x"}));
        for reason in ["nachricht", "loeschen", "system", "kalender"] {
            app.db.add_approval_rule(reason, "ask", None, None).unwrap();
        }
        assert_eq!(risk("GMAIL_FETCH_EMAILS"), Risk::Free);
        assert_eq!(risk("NOTION_CREATE_PAGE"), Risk::Free);
        assert!(
            crate::approvals::risk_reasons(&risk("GOOGLECALENDAR_EVENTS_LIST"))
                .contains(&crate::approvals::RiskReason::Calendar)
        );
        // A rule that names the tool asks as before.
        app.db
            .add_approval_rule("system", "ask", None, Some("NOTION_CREATE_PAGE"))
            .unwrap();
        assert_ne!(risk("NOTION_CREATE_PAGE"), Risk::Free);
        assert_eq!(risk("GMAIL_FETCH_EMAILS"), Risk::Free);
    }

    /// The Kalender prompt relies on this: a calendar read through `botctl plugin run` asks by
    /// itself (reason `kalender`), so the Orbi must not call `botctl approve` first. After
    /// "Immer erlauben" the same read runs without a card.
    #[test]
    fn a_calendar_read_through_plugin_run_asks_once_and_may_be_always_allowed() {
        let app = crate::runner::test_app();
        let arguments = json!({"calendar_id": "primary"});
        let risk = app.plugin_risk("bot", "GOOGLECALENDAR_EVENTS_LIST", &arguments);
        assert!(
            matches!(
                &risk,
                Risk::Ask {
                    reason: crate::approvals::RiskReason::Calendar,
                    ..
                }
            ),
            "{risk:?}"
        );
        // Writing an event is no read: no calendar card.
        let write = app.plugin_risk("bot", "GOOGLECALENDAR_CREATE_EVENT", &arguments);
        assert_eq!(write, Risk::Free);
        // Since 2026-12-16 a calendar read runs without a card; "Erst fragen" brings it back.
        assert!(
            app.allowed_without_card("bot", &risk, "Was steht heute an?")
                .is_some()
        );
        app.db
            .add_approval_rule("kalender", "ask", None, None)
            .unwrap();
        assert_eq!(
            app.allowed_without_card("bot", &risk, "Was steht heute an?"),
            None
        );
    }

    /// "Zuerst fragen" for one tool in the plugin's list (`dauerhaft` with the tool's name) holds
    /// also for a tool that has a reason of its own which asks nobody.
    #[test]
    fn ask_first_for_one_tool_holds_for_calendar_and_secret_tools() {
        let app = crate::runner::test_app();
        let other = app.db.create_bot("Milo", None, "claude", None, None, true);
        let arguments = json!({"calendar_id": "primary"});
        let free = |tool: &str| {
            let risk = app.plugin_risk("bot", tool, &arguments);
            app.allowed_without_card("bot", &risk, "Was steht heute an?")
                .is_some()
        };
        for tool in [
            "GOOGLECALENDAR_EVENTS_LIST",
            "GITHUB_CREATE_OR_UPDATE_A_REPOSITORY_SECRET",
        ] {
            assert!(free(tool), "{tool}");
            let contains = format!("mcp__composio__{}", tool.to_lowercase());
            app.db
                .add_approval_rule("dauerhaft", "ask", None, Some(&contains))
                .unwrap();
            assert!(!free(tool), "{tool}");
        }
        assert!(free("GOOGLECALENDAR_FIND_EVENT"), "only the named tool");
        // "Immer erlauben" on a card of the calendar does not lift the rule for the tool.
        app.db
            .add_approval_rule("kalender", "ask", None, None)
            .unwrap();
        assert!(!free("GOOGLECALENDAR_FIND_EVENT"));
        app.db
            .add_approval_rule("kalender", "allow", Some(&other.id), None)
            .unwrap();
        assert!(!free("GOOGLECALENDAR_FIND_EVENT"), "only for Milo");
        app.db
            .add_approval_rule("kalender", "allow", None, None)
            .unwrap();
        assert!(free("GOOGLECALENDAR_FIND_EVENT"));
        assert!(!free("GOOGLECALENDAR_EVENTS_LIST"));
    }

    #[test]
    fn composio_execution_only_includes_an_existing_account() {
        let without = App::composio_execution_body("orbitbot_own", None, &json!({}));
        assert!(without.get("connected_account_id").is_none());
        let with = App::composio_execution_body("orbitbot_own", Some("ca_own"), &json!({}));
        assert_eq!(with["connected_account_id"], "ca_own");
    }

    #[test]
    fn a_command_server_that_never_reads_its_input_times_out_instead_of_hanging() {
        let app = crate::runner::test_app();
        let server = McpServer {
            id: "m1".into(),
            name: "stumm".into(),
            kind: "command".into(),
            url: String::new(),
            command: "sh".into(),
            args: vec!["-c".into(), "sleep 30".into()],
            headers: json!([]),
            created_at: 0,
        };
        // More than a pipe holds: writing it here, before the timeout starts, used to block for good.
        let params = json!({"name": "x", "arguments": {"text": "x".repeat(2_000_000)}});
        let started = std::time::Instant::now();
        let error = app.mcp_command(&server, "tools/call", params).unwrap_err();
        assert_eq!(
            (error.error.status.as_u16(), error.error.code),
            (504, "upstream_timeout")
        );
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn invalid_composio_keys_leave_setup_available() {
        let failure = |status: u16| {
            composio_failure(
                reqwest::StatusCode::from_u16(status).unwrap(),
                format!("Composio HTTP {status}"),
            )
        };
        assert!(composio_needs_setup(&ApiError::bad(
            "composio_key_missing",
            "Add an API-key vault entry named `composio` with field `value` first"
        )));
        assert!(composio_needs_setup(&failure(401)));
        assert!(!composio_needs_setup(&failure(500)));
        assert!(!composio_needs_setup(&ApiError::upstream(
            "composio_unreachable",
            "Composio request failed: network"
        )));
    }

    #[test]
    fn composio_failures_are_typed_by_what_went_wrong() {
        let kind = |status: u16| {
            let error =
                composio_failure(reqwest::StatusCode::from_u16(status).unwrap(), "x".into());
            (error.status.as_u16(), error.code)
        };
        assert_eq!(kind(401), (502, "composio_key_rejected"));
        assert_eq!(kind(404), (404, "composio_not_found"));
        assert_eq!(kind(429), (502, "upstream_rate_limited"));
        assert_eq!(kind(504), (504, "upstream_timeout"));
        assert_eq!(kind(500), (502, "composio_unreachable"));
        assert_eq!(kind(422), (400, "composio_refused"));
    }
    #[test]
    fn an_email_draft_without_an_action_uses_the_mail_account_with_the_card_fields() {
        let draft = Draft {
            channel: "email".into(),
            recipients: vec!["a@example.invalid".into(), "b@example.invalid".into()],
            cc: vec!["c@example.invalid".into()],
            bcc: Vec::new(),
            subject: Some("Hallo".into()),
            body: "Text".into(),
            delivery: None,
            attachments: Vec::new(),
            in_reply_to: None,
            sender: None,
        };
        let outlook = mail_delivery_for("outlook", &draft);
        assert_eq!(outlook["tool"], "OUTLOOK_SEND_EMAIL");
        assert_eq!(
            outlook["arguments"],
            json!({"to": "a@example.invalid, b@example.invalid", "subject": "Hallo", "body": "Text", "cc_emails": ["c@example.invalid"]})
        );
        assert!(crate::outbound::delivery_sends_message(&outlook));
        let gmail = mail_delivery_for("gmail", &draft);
        assert_eq!(gmail["arguments"]["recipient_email"], "a@example.invalid");
        assert_eq!(
            gmail["arguments"]["extra_recipients"],
            json!(["b@example.invalid"])
        );
        assert_eq!(gmail["arguments"]["cc"], json!(["c@example.invalid"]));
        assert!(crate::outbound::delivery_sends_message(&gmail));
    }
}

#[cfg(test)]
mod opus_tests {
    use super::*;
    use std::io::{BufRead, Read, Write};

    fn command_server(script: &str) -> McpServer {
        McpServer {
            id: "m1".into(),
            name: "eigen".into(),
            kind: "command".into(),
            url: String::new(),
            command: "sh".into(),
            args: vec!["-c".into(), script.into()],
            headers: json!([]),
            created_at: 0,
        }
    }

    /// A command server that answers the call with a JSON-RPC error and stays alive: the caller
    /// gets that error at once (masked), not a timeout after the whole wait.
    #[test]
    fn a_command_servers_error_reaches_the_caller_masked_and_at_once() {
        let app = crate::runner::test_app();
        app.vault
            .save(
                &app.db,
                None,
                "eigen-token",
                "api_key",
                &json!({"value":"geheimwert-4711"}),
            )
            .unwrap();
        let server = command_server(
            r#"read a; read b; read c; echo '{"jsonrpc":"2.0","id":2,"error":{"code":-32602,"message":"Unknown tool, token geheimwert-4711"}}'; sleep 30"#,
        );
        let started = std::time::Instant::now();
        let error = app
            .mcp_command(&server, "tools/call", json!({"name":"x"}))
            .unwrap_err();
        assert_eq!(error.error.code, "mcp_failed", "{error:?}");
        let error = error.error;
        assert!(error.error.contains("Unknown tool"), "{}", error.error);
        assert!(!error.error.contains("geheimwert-4711"), "{}", error.error);
        assert!(started.elapsed() < Duration::from_millis(1500));
    }

    /// The Python SDK drops the calls it is working on when its input ends. This one dies then.
    #[test]
    fn a_command_server_keeps_its_input_until_it_has_answered() {
        let app = crate::runner::test_app();
        let server = command_server(
            r#"read a; echo '{"jsonrpc":"2.0","id":1,"result":{}}'; read b; read c; exec 3<&0; (cat <&3 >/dev/null; kill -9 $$) & sleep 0.4; echo '{"jsonrpc":"2.0","id":2,"result":{"ok":true}}'"#,
        );
        let answer = app
            .mcp_command(&server, "tools/call", json!({"name":"x"}))
            .unwrap();
        assert_eq!(answer, json!({"ok":true}));
    }

    /// `npx` starts the real server as a child: that one must not stay behind, neither after an
    /// answer nor after a timeout.
    #[test]
    fn what_a_command_server_started_ends_with_it() {
        let app = crate::runner::test_app();
        for (name, answer) in [
            (
                "answered",
                r#"echo '{"jsonrpc":"2.0","id":2,"result":{"ok":true}}';"#,
            ),
            ("silent", ""),
        ] {
            let file = app.cfg.data_dir.join(name);
            let server = command_server(&format!(
                "sleep 300 & echo $! > '{}'; read a; read b; read c; {answer} wait",
                file.display()
            ));
            let result = app.mcp_command(&server, "tools/call", json!({"name":"x"}));
            assert_eq!(result.is_ok(), !answer.is_empty(), "{name}: {result:?}");
            let child = std::fs::read_to_string(&file).unwrap();
            let runs = || {
                std::process::Command::new("kill")
                    .args(["-0", child.trim()])
                    .stderr(Stdio::null())
                    .status()
                    .unwrap()
                    .success()
            };
            let until = std::time::Instant::now() + Duration::from_secs(2);
            while runs() && std::time::Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(!runs(), "{name}: process {} still runs", child.trim());
        }
    }

    /// A server that took the call and ended without an answer may have run it. One that never got
    /// ready has not.
    #[test]
    fn a_command_server_that_dies_after_it_was_ready_leaves_the_call_unclear() {
        let app = crate::runner::test_app();
        let ready = r#"echo '{"jsonrpc":"2.0","id":1,"result":{}}'"#;
        for (script, unclear) in [
            (format!("read a; {ready}; read b; read c; exit 1"), true),
            ("read a; exit 1".into(), false),
            ("exit 1".into(), false),
            (
                format!(
                    r#"read a; {ready}; read b; read c; echo '{{"jsonrpc":"2.0","id":2,"error":{{"message":"nein"}}}}'"#
                ),
                false,
            ),
        ] {
            let error = app
                .mcp_command(
                    &command_server(&script),
                    "tools/call",
                    json!({"name":"send_message"}),
                )
                .unwrap_err();
            assert_eq!(error.unclear, unclear, "{script}: {error:?}");
        }
    }

    /// An HTTP server that says "200" and nothing about the call: neither done nor failed.
    #[test]
    fn an_http_answer_without_the_result_of_the_call_is_unclear() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let request: Value = serde_json::from_slice(&body).unwrap();
                let reply = match request["method"].as_str().unwrap_or_default() {
                    "initialize" => json!({"jsonrpc":"2.0","id":1,"result":{}}).to_string(),
                    "tools/call" if first.contains("/leer") => String::new(),
                    "tools/call" if first.contains("/andere") => {
                        json!({"jsonrpc":"2.0","id":7,"result":{}}).to_string()
                    }
                    "tools/call" if first.contains("/fehler") => {
                        json!({"jsonrpc":"2.0","id":2,"error":{"message":"nein"}}).to_string()
                    }
                    "tools/call" => serde_json::to_string_pretty(
                        &json!({"jsonrpc":"2.0","id":2,"result":{"ok":true}}),
                    )
                    .unwrap(),
                    _ => String::new(),
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                );
            }
        });
        let app = crate::runner::test_app();
        let call = |path: &str| {
            let server = McpServer {
                kind: "https".into(),
                url: format!("{base}/{path}"),
                ..command_server("")
            };
            app.mcp_https(&server, "tools/call", json!({"name":"send_message"}))
        };
        for (path, unclear) in [("leer", true), ("andere", true), ("fehler", false)] {
            let error = call(path).unwrap_err();
            assert_eq!(error.unclear, unclear, "{path}: {error:?}");
        }
        assert_eq!(call("gut").unwrap(), json!({"ok":true}));
    }

    /// Streamable HTTP: a server that hands out an `Mcp-Session-Id` at `initialize` refuses every
    /// later request without it (MCP 2025-03-26). The id goes along with every later request.
    #[test]
    fn an_http_server_gets_its_session_id_back() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/mcp", listener.local_addr().unwrap());
        let (sender, seen) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let (mut session, mut length) = (None, 0);
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    let lower = line.to_lowercase();
                    if let Some(value) = lower.strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                    if let Some(value) = lower.strip_prefix("mcp-session-id:") {
                        session = Some(value.trim().to_string());
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let request: Value = serde_json::from_slice(&body).unwrap();
                let method = request["method"].as_str().unwrap_or("").to_string();
                let _ = sender.send((method.clone(), session.clone()));
                let notification = method.starts_with("notifications/");
                let (status, extra, reply) = if method == "initialize" {
                    (
                        "200 OK",
                        "Mcp-Session-Id: sitzung-1\r\n",
                        json!({"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-03-26"}})
                            .to_string(),
                    )
                } else if session.as_deref() != Some("sitzung-1") {
                    ("400 Bad Request", "", "no session".to_string())
                } else if notification == request.get("id").is_some() {
                    // Like the official TypeScript SDK: a notification with an id, also null, is refused.
                    (
                        "400 Bad Request",
                        "",
                        "Invalid JSON-RPC message".to_string(),
                    )
                } else if notification {
                    ("202 Accepted", "", String::new())
                } else {
                    (
                        "200 OK",
                        "",
                        json!({"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"lesen"}]}})
                            .to_string(),
                    )
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                );
            }
        });
        let app = crate::runner::test_app();
        let server = McpServer {
            id: "m2".into(),
            name: "fern".into(),
            kind: "https".into(),
            url,
            command: String::new(),
            args: Vec::new(),
            headers: json!([]),
            created_at: 0,
        };
        let result = app.mcp_https(&server, "tools/list", json!({})).unwrap();
        assert_eq!(result["tools"][0]["name"], "lesen");
        let requests: Vec<(String, Option<String>)> = seen.try_iter().collect();
        assert_eq!(requests.len(), 3, "{requests:?}");
        assert_eq!(requests[0], ("initialize".into(), None));
        for (method, session) in &requests[1..] {
            assert_eq!(session.as_deref(), Some("sitzung-1"), "{method}");
        }
    }
}
