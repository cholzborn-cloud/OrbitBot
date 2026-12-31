//! 1Password for logins (step 7, ADR 29 D13, D14).
//!
//! The reader sits behind the `OnePassword` trait: the real one runs the `op` program of the
//! server with a service account token in the child's environment only; a file-backed fake serves
//! tests and the e2e checks. Without `op` (or without a token) everything answers "not connected".
//!
//! A login from 1Password always needs the user's own "Erlauben" (reason `geheimnis`, no "Immer
//! erlauben"). The values it reads go into the vault's temporary mask set, then into the Orbi's
//! browser through `agent-browser batch` on stdin. They are never stored, never in a log.

use crate::browser_form::{self, Credentials, End, OrbiBrowser};
use crate::runner::App;
use crate::vault::{login_answer, site_of};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The reserved server secret that holds the service account token.
pub const TOKEN_SECRET: &str = "onepassword";

/// Where the user learns how to make a service account.
pub const SERVICE_ACCOUNT_DOCS: &str =
    "https://developer.1password.com/docs/service-accounts/get-started/";

/// The ids of the connect cards that still wait, comma separated (meta key).
const CONNECT_CARDS_META: &str = "onepassword_connect_cards";

/// How long one `op` call may take.
const OP_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpError {
    /// No `op` program, or no token: nothing to ask.
    NotConnected,
    /// `op` ran and failed; the text is masked.
    Failed(String),
}

/// One login item the service account can see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpItem {
    pub title: String,
    pub vault: String,
    /// The ids `op read` takes: titles with `/` or `(` are not valid in a reference.
    pub item_id: String,
    pub vault_id: String,
    /// The websites the item is saved for (hosts only, lowercase).
    pub hosts: Vec<String>,
}

pub trait OnePassword: Send + Sync {
    /// Whether the token works.
    fn status(&self, token: &str) -> Result<(), OpError>;
    /// The login items of the dedicated vault (titles only).
    fn list_titles(&self, token: &str) -> Result<Vec<OpItem>, OpError>;
    /// One value by reference (`op://<vault>/<item>/<field>`).
    fn read(&self, token: &str, reference: &str) -> Result<String, OpError>;
}

/// The program of the host: `op`, found on a PATH.
pub struct OpCli {
    program: Option<PathBuf>,
}

impl OpCli {
    /// Looks for `op` in `path` (a `PATH` value). Never reads the process environment itself, so a
    /// test can point it at an empty folder.
    pub fn with_path(path: Option<OsString>) -> Self {
        let program = path.and_then(|path| {
            std::env::split_paths(&path)
                .map(|dir| dir.join("op"))
                .find(|candidate| candidate.is_file())
        });
        Self { program }
    }

    pub fn from_env() -> Self {
        Self::with_path(std::env::var_os("PATH"))
    }

    /// Runs `op args` with the token in the child's environment only. The output is capped and
    /// the call ends after `OP_TIMEOUT`.
    fn run(&self, token: &str, args: &[&str]) -> Result<String, OpError> {
        let program = self.program.as_ref().ok_or(OpError::NotConnected)?;
        let mut child = Command::new(program)
            .args(args)
            .env_clear()
            .env("HOME", std::env::var_os("HOME").unwrap_or_default())
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("OP_SERVICE_ACCOUNT_TOKEN", token)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| OpError::NotConnected)?;
        let readers: Vec<_> = [
            child.stdout.take().map(read_capped),
            child.stderr.take().map(read_capped),
        ]
        .into_iter()
        .flatten()
        .collect();
        let deadline = Instant::now() + OP_TIMEOUT;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(OpError::Failed("1Password antwortet nicht.".into()));
                }
            }
        };
        let mut out = readers
            .into_iter()
            .map(|reader| reader.join().unwrap_or_default());
        let stdout = out.next().unwrap_or_default();
        let stderr = out.next().unwrap_or_default();
        if status.success() {
            Ok(stdout)
        } else {
            let text = stderr.replace(token, "••••••");
            let first = text.lines().next().unwrap_or("").trim();
            Err(OpError::Failed(if first.is_empty() {
                "1Password hat den Aufruf abgelehnt.".into()
            } else {
                first.chars().take(200).collect()
            }))
        }
    }
}

/// The lowercase host of an address, or of a bare domain.
fn host_of(url: &str) -> Option<String> {
    let url = url.trim();
    let url = if url.contains("://") {
        url.to_string()
    } else {
        format!("https://{url}")
    };
    reqwest::Url::parse(&url)
        .ok()?
        .host_str()
        .map(str::to_ascii_lowercase)
}

/// Whether `site` ("https://host:port") belongs to one of the item's websites: the same host
/// (without a leading `www.`) or a subdomain of it. `otto-de.login-check.example` is not `otto.de`.
pub fn site_matches(site: &str, hosts: &[String]) -> bool {
    let Some(host) = host_of(site) else {
        return false;
    };
    let host = host.strip_prefix("www.").unwrap_or(&host);
    hosts.iter().any(|item| {
        let item = item.strip_prefix("www.").unwrap_or(item);
        host == item || host.ends_with(&format!(".{item}"))
    })
}

/// Reads a pipe to its end on a thread, keeping at most 1 MB.
fn read_capped(mut pipe: impl Read + Send + 'static) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = (&mut pipe).take(1 << 20).read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

impl OnePassword for OpCli {
    fn status(&self, token: &str) -> Result<(), OpError> {
        self.run(token, &["whoami"]).map(|_| ())
    }

    fn list_titles(&self, token: &str) -> Result<Vec<OpItem>, OpError> {
        let text = self.run(token, &["item", "list", "--format", "json"])?;
        let items: Value = serde_json::from_str(&text)
            .map_err(|_| OpError::Failed("1Password hat eine unlesbare Liste geschickt.".into()))?;
        Ok(items
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| {
                item["category"]
                    .as_str()
                    .is_none_or(|category| category.eq_ignore_ascii_case("LOGIN"))
            })
            .filter_map(|item| {
                let hosts = item["urls"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|url| url["href"].as_str())
                    .filter_map(host_of)
                    .collect();
                Some(OpItem {
                    title: item["title"].as_str()?.to_string(),
                    vault: item["vault"]["name"].as_str()?.to_string(),
                    item_id: item["id"].as_str()?.to_string(),
                    vault_id: item["vault"]["id"].as_str()?.to_string(),
                    hosts,
                })
            })
            .collect())
    }

    fn read(&self, token: &str, reference: &str) -> Result<String, OpError> {
        if !reference.starts_with("op://") {
            return Err(OpError::Failed("Das ist keine 1Password-Referenz.".into()));
        }
        self.run(token, &["read", "--no-newline", reference])
    }
}

/// A fake that reads its items from a JSON file at every call, for tests and the e2e checks:
/// `{"items":[{"title":"otto.de","vault":"OrbitBot","urls":["https://www.otto.de"],"username":"ich@example.org","password":"…"}]}`.
/// A missing file is a missing `op`.
pub struct FileFake {
    path: PathBuf,
}

impl FileFake {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    fn items(&self) -> Result<Vec<Value>, OpError> {
        let text = std::fs::read_to_string(&self.path).map_err(|_| OpError::NotConnected)?;
        let file: Value = serde_json::from_str(&text)
            .map_err(|_| OpError::Failed("Die Probedatei ist kein JSON.".into()))?;
        Ok(file["items"].as_array().cloned().unwrap_or_default())
    }
}

impl OnePassword for FileFake {
    fn status(&self, _token: &str) -> Result<(), OpError> {
        self.items().map(|_| ())
    }

    fn list_titles(&self, _token: &str) -> Result<Vec<OpItem>, OpError> {
        Ok(self
            .items()?
            .iter()
            .filter_map(|item| {
                let vault = item["vault"].as_str().unwrap_or("OrbitBot").to_string();
                let title = item["title"].as_str()?.to_string();
                Some(OpItem {
                    item_id: title.clone(),
                    vault_id: vault.clone(),
                    hosts: item["urls"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|url| host_of(url.as_str()?))
                        .collect(),
                    title,
                    vault,
                })
            })
            .collect())
    }

    fn read(&self, _token: &str, reference: &str) -> Result<String, OpError> {
        let rest = reference
            .strip_prefix("op://")
            .ok_or_else(|| OpError::Failed("Das ist keine 1Password-Referenz.".into()))?;
        let mut parts = rest.splitn(3, '/');
        let (vault, title, field) = (parts.next(), parts.next(), parts.next());
        let (Some(vault), Some(title), Some(field)) = (vault, title, field) else {
            return Err(OpError::Failed("Die Referenz ist unvollständig.".into()));
        };
        self.items()?
            .iter()
            .find(|item| {
                item["title"].as_str() == Some(title)
                    && item["vault"].as_str().unwrap_or("OrbitBot") == vault
            })
            .and_then(|item| item[field].as_str().map(String::from))
            .ok_or_else(|| OpError::Failed("Das Feld gibt es nicht.".into()))
    }
}

/// The reader of this server: the fake when `ORBITBOT_ONEPASSWORD_FIXTURE` names a file and the
/// test mode is on (`ORBITBOT_TEST_MODE=1`, which only the e2e config sets: a real service never
/// trusts a plain file as 1Password), else the `op` program.
pub fn from_env() -> Arc<dyn OnePassword> {
    if crate::teach::test_mode()
        && let Some(path) =
            std::env::var_os("ORBITBOT_ONEPASSWORD_FIXTURE").filter(|p| !p.is_empty())
    {
        return Arc::new(FileFake::new(path));
    }
    Arc::new(OpCli::from_env())
}

/// What the status check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpState {
    Connected,
    /// No token saved yet.
    NoToken,
    /// A token is saved, but the server has no `op` program.
    NoProgram,
    Failed(String),
}

impl OpState {
    pub fn connected(&self) -> bool {
        *self == Self::Connected
    }

    pub fn to_json(&self) -> Value {
        let (state, message) = match self {
            Self::Connected => ("connected", "1Password ist verbunden.".to_string()),
            Self::NoToken => ("no_token", "Noch kein Service-Konto gespeichert.".into()),
            Self::NoProgram => (
                "no_program",
                "Programm 1Password fehlt auf dem Server".into(),
            ),
            Self::Failed(why) => ("error", why.clone()),
        };
        json!({ "connected": self.connected(), "state": state, "message": message })
    }
}

/// A login the user has to allow before it is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpLogin {
    pub title: String,
    pub vault: String,
    pub item_id: String,
    pub vault_id: String,
    /// "https://host", from the page the Orbi named.
    pub site: String,
    /// The websites 1Password has for the item (hosts).
    pub hosts: Vec<String>,
}

impl OpLogin {
    /// The words of the approval card (D14).
    pub fn card_text(&self) -> String {
        let domain = self
            .site
            .split_once("://")
            .map_or(self.site.as_str(), |(_, rest)| rest);
        if site_matches(&self.site, &self.hosts) {
            return format!("Meldet sich bei {domain} mit deinem Login aus 1Password an.");
        }
        // The item belongs to another website: say so plainly, the user decides.
        let own = if self.hosts.is_empty() {
            "hat in 1Password keine Website".to_string()
        } else {
            format!("gehört zu {}", self.hosts.join(", "))
        };
        format!(
            "Achtung: Der Eintrag „{}“ {own}, die Seite ist aber {domain}. Trotzdem mit dem Login aus 1Password anmelden?",
            self.title
        )
    }
}

/// Step two of the lookup order in `browser_login`: the vault had no entry called `name`; is there
/// a 1Password item with that title? Titles are not unique: the one saved for the website of `url`
/// goes first. Nothing is read yet, the user decides first.
pub fn login_for(
    items: Vec<OpItem>,
    name: &str,
    url: Option<&str>,
) -> Result<Option<crate::vault::Login>, String> {
    let wanted = name.trim();
    let mut found: Vec<OpItem> = items
        .into_iter()
        .filter(|item| item.title.trim().eq_ignore_ascii_case(wanted))
        .collect();
    if found.is_empty() {
        return Ok(None);
    }
    let site = url.and_then(site_of).ok_or_else(|| {
        "Nenne die Seite, auf der du dich anmeldest: botctl browser login NAME --url <seite>"
            .to_string()
    })?;
    let own = found
        .iter()
        .position(|item| site_matches(&site, &item.hosts))
        .unwrap_or(0);
    let item = found.swap_remove(own);
    Ok(Some(crate::vault::Login::OnePassword(OpLogin {
        title: item.title,
        vault: item.vault,
        item_id: item.item_id,
        vault_id: item.vault_id,
        site,
        hosts: item.hosts,
    })))
}

/// Whether `login` may be filled on `page`: on the site the user allowed, and when that is the
/// item's own website also on its other pages (a redirect to `www.`, the password on `login.`),
/// over https on the usual port. A foreign website the user allowed counts for exactly that one.
fn may_fill(login: &OpLogin, page: &str) -> bool {
    let Some(site) = site_of(page) else {
        return false;
    };
    let plain = |site: &str| {
        site.strip_prefix("https://")
            .is_some_and(|host| !host.contains(':'))
    };
    site == login.site
        || (plain(&site)
            && plain(&login.site)
            && site_matches(&login.site, &login.hosts)
            && site_matches(&site, &login.hosts))
}

impl App {
    fn onepassword(&self) -> Arc<dyn OnePassword> {
        self.onepassword
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// The service account token, if the user saved one.
    fn onepassword_token(&self) -> Option<String> {
        // `op` would get the token by its environment, which every program of the user can read.
        if self.on_mac() {
            return None;
        }
        let entry = self.db.vault_entry_by_name(TOKEN_SECRET)?;
        self.vault
            .values(&entry)
            .ok()?
            .get("value")?
            .as_str()
            .map(String::from)
            .filter(|token| !token.is_empty())
    }

    /// Whether 1Password can be asked right now.
    pub fn onepassword_state(&self) -> OpState {
        let Some(token) = self.onepassword_token() else {
            return OpState::NoToken;
        };
        match self.onepassword().status(&token) {
            Ok(()) => OpState::Connected,
            Err(OpError::NotConnected) => OpState::NoProgram,
            Err(OpError::Failed(why)) => OpState::Failed(self.vault.mask(&why)),
        }
    }

    /// The titles of the dedicated vault, empty without a saved token. An error means that a token
    /// is saved but 1Password could not be asked: "not there" would be wrong.
    pub fn onepassword_titles(&self) -> Result<Vec<OpItem>, OpError> {
        match self.onepassword_token() {
            Some(token) => self.onepassword().list_titles(&token),
            None => Ok(Vec::new()),
        }
    }

    /// After "Erlauben": reads the login, masks it, fills it into the Orbi's browser. `may_fill`
    /// checks the page the browser is on before each field.
    pub fn onepassword_login(
        &self,
        bot_id: &str,
        login: &OpLogin,
        url: &str,
    ) -> Result<Value, String> {
        let turn = self.current_turn(bot_id); // first: 1Password takes its time to answer
        if !self.browser() {
            return Err("The browser is off on this computer".into());
        }
        let token = self
            .onepassword_token()
            .ok_or("1Password ist nicht verbunden.")?;
        let op = self.onepassword();
        let reference = |field: &str| format!("op://{}/{}/{field}", login.vault_id, login.item_id);
        let read = |field: &str| -> Result<String, String> {
            op.read(&token, &reference(field))
                .map_err(|error| match error {
                    OpError::NotConnected => "Programm 1Password fehlt auf dem Server".to_string(),
                    OpError::Failed(why) => self.vault.mask(&why),
                })
        };
        // A login without a user name field is fine (some sites only ask for the password).
        let username = read("username").unwrap_or_default();
        let password = read("password")?;
        // From here on the values are masked in every card, log line and error, for 10 minutes.
        self.vault.add_temp_mask(&username);
        self.vault.add_temp_mask(&password);
        let driver = OrbiBrowser::in_turn(self, bot_id, turn);
        browser_form::open(&driver, url)?;
        let end = browser_form::login(
            &driver,
            &Credentials {
                username: &username,
                password: &password,
                code: &|| None,
            },
            &|page| !may_fill(login, page),
        )?;
        if let End::Foreign(page) = &end {
            return Err(format!(
                "Der Browser ist nicht auf {}, sondern jetzt auf {}; dort wurde nichts eingetragen.",
                login.site,
                site_of(page).unwrap_or_else(|| "einer anderen Seite".into())
            ));
        }
        Ok(login_answer(&end, &login.title, self.pc.has_live_screen()))
    }

    /// Called after the token was saved through its secure form: runs the status check, shows the
    /// result in the chat and turns the connect card to "connected" when it works.
    pub fn onepassword_after_save(&self, bot_id: &str) {
        let state = self.onepassword_state();
        if state.connected() {
            // Every connect card that still waits turns "connected", not only the newest one.
            let ids = self.db.meta(CONNECT_CARDS_META).unwrap_or_default();
            for id in ids.split(',').filter_map(|id| id.parse::<i64>().ok()) {
                if let Some(mut message) = self.db.message(id)
                    && let Some(card) = message.card.as_mut()
                    && card["status"] != "replaced"
                {
                    card["status"] = json!("connected");
                    if self.db.set_card(message.id, card).is_ok() {
                        self.push_message(&message);
                    }
                }
            }
            let _ = self.db.set_meta(CONNECT_CARDS_META, "");
            return;
        }
        let text = match &state {
            OpState::NoProgram => "Programm 1Password fehlt auf dem Server".to_string(),
            OpState::Failed(why) => why.clone(),
            _ => "Noch kein Service-Konto gespeichert.".to_string(),
        };
        let _ = self.add_card(
            bot_id,
            json!({"kind":"line", "icon":"alert", "title":"1Password", "text":text}),
        );
    }

    /// The connect card (the existing one, for the plugin `1password`) and the secure form for the
    /// token. The Orbi only asks for them; the token goes from the form straight into the vault.
    pub fn onepassword_connect_cards(&self, bot_id: &str) -> Result<i64, String> {
        let connect = self
            .add_card(
                bot_id,
                json!({"kind":"connect", "plugin":"1password", "url":SERVICE_ACCOUNT_DOCS, "status":"pending", "manual":true}),
            )
            .map_err(|error| error.to_string())?;
        self.replace_older_cards(&connect);
        // Keep the newest 20 waiting cards.
        let mut waiting: Vec<String> = self
            .db
            .meta(CONNECT_CARDS_META)
            .unwrap_or_default()
            .split(',')
            .filter(|id| !id.is_empty())
            .map(String::from)
            .collect();
        waiting.push(connect.id.to_string());
        let skip = waiting.len().saturating_sub(20);
        self.db
            .set_meta(CONNECT_CARDS_META, &waiting[skip..].join(","))
            .map_err(|error| error.to_string())?;
        let form = self
            .add_card(
                bot_id,
                json!({"kind":"secureForm", "secretName":TOKEN_SECRET, "label":"Schlüssel des 1Password-Service-Kontos", "secretKind":"api_key", "fields":["value"], "status":"pending"}),
            )
            .map_err(|error| error.to_string())?;
        self.replace_older_cards(&form);
        Ok(form.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn asking_again_for_1password_leaves_one_pair_of_cards() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true).id;
        app.onepassword_connect_cards(&bot).unwrap();
        app.onepassword_connect_cards(&bot).unwrap();
        let cards = app.db.messages_page(&bot, None, 50, None);
        let open: Vec<String> = cards
            .into_iter()
            .filter_map(|m| m.card)
            .filter(|card| card["status"] == "pending")
            .map(|card| card["kind"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(open, ["connect", "secureForm"]);
    }

    fn fixture(dir: &std::path::Path) -> PathBuf {
        let path = dir.join("op.json");
        std::fs::write(
            &path,
            r#"{"items":[{"title":"otto.de","vault":"OrbitBot","urls":["https://www.otto.de"],"username":"ich@example.org","password":"geheim-pass-99"}]}"#,
        )
        .unwrap();
        path
    }

    #[test]
    fn onepassword_not_connected_without_op() {
        let empty = std::env::temp_dir().join(format!("orbitbot-op-{}", crate::short_id()));
        std::fs::create_dir_all(&empty).unwrap();
        let cli = OpCli::with_path(Some(empty.clone().into_os_string()));
        assert_eq!(cli.status("t"), Err(OpError::NotConnected));
        assert_eq!(cli.list_titles("t"), Err(OpError::NotConnected));
        assert_eq!(cli.read("t", "op://a/b/c"), Err(OpError::NotConnected));
        assert!(OpCli::with_path(None).program.is_none());
        std::fs::remove_dir_all(&empty).unwrap();
        // The app: no token, then a token but no program.
        let app = crate::runner::test_app();
        *app.onepassword.write().unwrap() = Arc::new(FileFake::new("/nicht/da.json"));
        assert_eq!(app.onepassword_state(), OpState::NoToken);
        app.vault
            .save(
                &app.db,
                None,
                TOKEN_SECRET,
                "api_key",
                &json!({"value": "ops_token_1234"}),
            )
            .unwrap();
        assert_eq!(app.onepassword_state(), OpState::NoProgram);
        // Not an empty list: nobody looked.
        assert_eq!(app.onepassword_titles(), Err(OpError::NotConnected));
        assert_eq!(
            app.onepassword_state().to_json()["message"],
            "Programm 1Password fehlt auf dem Server"
        );
    }

    fn find(
        app: &App,
        name: &str,
        url: Option<&str>,
    ) -> Result<Option<crate::vault::Login>, String> {
        login_for(app.onepassword_titles().unwrap(), name, url)
    }

    #[test]
    fn of_two_items_with_one_title_the_one_of_the_website_is_taken() {
        let app = crate::runner::test_app();
        let path = crate::runner::test_dir().join("op.json");
        *app.onepassword.write().unwrap() = Arc::new(FileFake::new(path.clone()));
        app.vault
            .save(
                &app.db,
                None,
                TOKEN_SECRET,
                "api_key",
                &json!({"value": "ops_t"}),
            )
            .unwrap();
        let a = json!({"title": "Google", "vault": "A", "urls": ["https://fremd.example"]});
        let b = json!({"title": "Google", "vault": "B", "urls": ["https://accounts.google.com"]});
        let taken = |items: [&Value; 2], url: &str| {
            std::fs::write(&path, json!({ "items": items }).to_string()).unwrap();
            let Some(crate::vault::Login::OnePassword(login)) =
                find(&app, "google", Some(url)).unwrap()
            else {
                panic!("expected a 1Password login");
            };
            let warns = login.card_text().starts_with("Achtung: ");
            (login.vault_id, warns)
        };
        let google = "https://accounts.google.com/signin";
        assert_eq!(taken([&a, &b], google), ("B".into(), false));
        assert_eq!(taken([&b, &a], google), ("B".into(), false));
        // Neither fits: the first one, with the warning.
        assert_eq!(taken([&a, &b], "https://x.example"), ("A".into(), true));
    }

    #[test]
    fn a_login_follows_its_own_website_but_no_other() {
        let login = |site: &str, host: &str| OpLogin {
            title: "otto.de".into(),
            vault: "OrbitBot".into(),
            item_id: "i".into(),
            vault_id: "v".into(),
            site: site.into(),
            hosts: vec![host.into()],
        };
        let own = login("https://otto.de", "www.otto.de");
        for page in [
            "https://otto.de/",
            "https://www.otto.de/login",
            "https://login.otto.de",
        ] {
            assert!(may_fill(&own, page), "{page}");
        }
        for page in [
            "http://www.otto.de",
            "https://otto.de.boese.example",
            "https://evilotto.de",
            "https://www.otto.de:8443",
            "about:blank",
        ] {
            assert!(!may_fill(&own, page), "{page}");
        }
        // Allowed on the warning card: that one website, not the item's own as well.
        let foreign = login("https://fremd.example", "otto.de");
        assert!(may_fill(&foreign, "https://fremd.example/login"));
        for page in ["https://www.fremd.example", "https://otto.de"] {
            assert!(!may_fill(&foreign, page), "{page}");
        }
    }

    #[test]
    fn the_fake_finds_a_login_and_needs_a_site() {
        let app = crate::runner::test_app();
        let dir = crate::runner::test_dir();
        *app.onepassword.write().unwrap() = Arc::new(FileFake::new(fixture(&dir)));
        app.vault
            .save(
                &app.db,
                None,
                TOKEN_SECRET,
                "api_key",
                &json!({"value": "ops_token_1234"}),
            )
            .unwrap();
        assert_eq!(app.onepassword_state(), OpState::Connected);
        let found = find(&app, "OTTO.de", Some("https://www.otto.de/login?x=1")).unwrap();
        let Some(crate::vault::Login::OnePassword(login)) = found else {
            panic!("expected a 1Password login");
        };
        assert_eq!(login.site, "https://www.otto.de");
        assert_eq!(
            login.card_text(),
            "Meldet sich bei www.otto.de mit deinem Login aus 1Password an."
        );
        // Without a page there is nothing to show the user.
        assert!(find(&app, "otto.de", None).unwrap_err().contains("--url"));
        assert!(
            find(&app, "gibts-nicht", Some("https://x.de"))
                .unwrap()
                .is_none()
        );
    }

    /// An app whose `agent-browser` is a stand-in, the login it may fill, and the folder of the stand-in.
    fn signing_in() -> (Arc<App>, OpLogin, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("orbitbot-op-login-{}", crate::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Stands in for agent-browser: logs its arguments and what comes in on stdin, and answers each
        // step. The page has a login form until Enter was pressed. As long as there is a file `hold`,
        // the look at it takes, and `looked` says that it began.
        let script = format!(
            r#"#!/bin/sh
cd '{}' || exit 1
echo "$*" >> argv
cat > now
cat now >> fills
case "$(cat now)" in
*'stringify(orbitForms.login()'*) while [ -e hold ]; do touch looked; sleep 0.05; done
if [ -e sent ]; then r='{{\"url\":\"https://www.otto.de/konto\",\"signedIn\":true}}'; else r='{{\"url\":\"https://www.otto.de/login\",\"user\":true,\"password\":true,\"submit\":true}}'; fi;;
*'stringify(orbitForms.ready('*) r='\"key\"';;
*) r='{{\"ok\":true}}';;
esac
grep -q '\["press",' now && touch sent
steps=
for _ in $(grep -o '\["[a-z]*",' now); do steps="$steps,{{\"success\":true,\"result\":{{\"url\":\"https://www.otto.de/login\",\"result\":\"$r\"}}}}"; done
printf '[%s]' "${{steps#,}}"
"#,
            dir.display()
        );
        let bin = dir.join("agent-browser");
        std::fs::write(&bin, script).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let data = crate::runner::test_dir();
        let pc = crate::computer::Computer::parse(
            "local",
            data.join("ws").display().to_string(),
            dir.clone(),
            0,
        )
        .unwrap();
        let app = crate::runner::test_app_on(data.clone(), pc);
        app.browser
            .store(true, std::sync::atomic::Ordering::Relaxed);
        *app.onepassword.write().unwrap() = Arc::new(FileFake::new(fixture(&data)));
        app.vault
            .save(
                &app.db,
                None,
                TOKEN_SECRET,
                "api_key",
                &json!({"value": "ops_token_1234"}),
            )
            .unwrap();
        let login = OpLogin {
            title: "otto.de".into(),
            vault: "OrbitBot".into(),
            item_id: "otto.de".into(),
            vault_id: "OrbitBot".into(),
            site: "https://www.otto.de".into(),
            hosts: vec!["www.otto.de".into()],
        };
        (app, login, dir)
    }

    #[test]
    fn onepassword_values_masked_and_cleared() {
        let (app, login, dir) = signing_in();
        let done = app
            .onepassword_login("bot", &login, "https://www.otto.de/login")
            .unwrap();
        assert_eq!(done["status"], "done");
        // The values went in on stdin, never into an argument.
        let argv = std::fs::read_to_string(dir.join("argv")).unwrap();
        let fills = std::fs::read_to_string(dir.join("fills")).unwrap();
        assert!(
            !argv.contains("geheim-pass-99") && !argv.contains("ich@example.org"),
            "{argv}"
        );
        assert!(fills.contains("geheim-pass-99") && fills.contains("ich@example.org"));
        // Masked everywhere the vault masks (cards, errors, logs) ...
        let now = Instant::now();
        assert!(
            !app.vault
                .mask_at("Passwort geheim-pass-99!", now)
                .contains("geheim-pass-99")
        );
        assert!(
            !app.vault
                .mask_at("ich@example.org", now)
                .contains("ich@example.org")
        );
        assert_eq!(app.vault.temp_mask_count(), 2);
        // ... for 10 minutes, then the set is empty again.
        let later = now + crate::vault::TEMP_MASK_TTL + Duration::from_secs(1);
        assert!(
            app.vault
                .mask_at("geheim-pass-99", later)
                .contains("geheim-pass-99")
        );
        app.vault.expire_temp_masks_at(later);
        assert_eq!(app.vault.temp_mask_count(), 0);
        // The user allowed "otto.de", the website sends the browser on to "www.otto.de".
        std::fs::remove_file(dir.join("sent")).unwrap();
        let short = OpLogin {
            site: "https://otto.de".into(),
            ..login.clone()
        };
        let done = app
            .onepassword_login("bot", &short, "https://otto.de")
            .unwrap();
        assert_eq!(done["status"], "done");
        // A page that is not the allowed site gets nothing.
        let other = OpLogin {
            site: "https://boese.example".into(),
            ..login
        };
        let _ = std::fs::remove_file(dir.join("fills"));
        let _ = std::fs::remove_file(dir.join("sent"));
        let error = app
            .onepassword_login("bot", &other, "https://boese.example/x")
            .unwrap_err();
        assert!(error.contains("nicht auf https://boese.example"), "{error}");
        assert!(error.contains("jetzt auf https://www.otto.de"), "{error}");
        let fills = std::fs::read_to_string(dir.join("fills")).unwrap();
        assert!(!fills.contains("geheim-pass-99"), "nothing was filled");
        assert!(!fills.contains("ich@example.org"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_stopped_turn_signs_in_nowhere() {
        const SHOP: &str = "https://www.otto.de/login";
        let (app, login, dir) = signing_in();
        let fills = || std::fs::read_to_string(dir.join("fills")).unwrap_or_default();
        let entry =
            json!({"url": SHOP, "username": "ich@example.org", "password": "geheim-pass-99"});
        app.vault
            .save(&app.db, None, "laden", "login", &entry)
            .unwrap();
        // Stopped while the login looks at the page: the form it finds then stays empty.
        app.test_set_run("bot", "user", 1);
        std::fs::write(dir.join("hold"), "").unwrap();
        let signing = std::thread::spawn({
            let (app, login) = (app.clone(), login.clone());
            move || app.onepassword_login("bot", &login, SHOP)
        });
        let started = Instant::now();
        while !dir.join("looked").exists() {
            assert!(started.elapsed() < Duration::from_secs(20), "no look");
            std::thread::sleep(Duration::from_millis(10));
        }
        app.test_abort_run("bot");
        std::fs::remove_file(dir.join("hold")).unwrap();
        let error = signing.join().unwrap().unwrap_err();
        assert!(error.contains("angehalten"), "{error}");
        let seen = fills();
        assert!(!seen.contains("geheim-pass-99") && !seen.contains("ich@example.org"));
        assert!(!seen.contains(r#"["press","#));
        // The same for a login of the vault: the browser is not even asked.
        let error = app.browser_login("bot", "laden", None, None).unwrap_err();
        assert!(error.contains("angehalten"), "{error}");
        assert_eq!(fills(), seen);
        // A payment the user approved goes on.
        browser_form::open(&OrbiBrowser::new(&app, "bot"), SHOP).unwrap();
        // The next turn has the browser now, not the one before it.
        app.test_set_run("bot", "user", 2);
        assert!(browser_form::open(&OrbiBrowser::in_turn(&app, "bot", Some(1)), SHOP).is_err());
        let done = app.onepassword_login("bot", &login, SHOP).unwrap();
        assert_eq!(done["status"], "done");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_token_goes_to_the_child_environment_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("orbitbot-op-env-{}", crate::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = format!(
            "#!/bin/sh\necho \"$*\" > '{0}/argv'\necho \"$OP_SERVICE_ACCOUNT_TOKEN\" > '{0}/token'\necho '[{{\"id\":\"it1\",\"title\":\"Amazon (privat) / ich@example.com\",\"category\":\"LOGIN\",\"urls\":[{{\"href\":\"https://www.amazon.de/ap/signin\"}}],\"vault\":{{\"id\":\"v1\",\"name\":\"OrbitBot\"}}}},{{\"id\":\"it2\",\"title\":\"Karte\",\"category\":\"CREDIT_CARD\",\"vault\":{{\"id\":\"v1\",\"name\":\"OrbitBot\"}}}}]'\n",
            dir.display()
        );
        let bin = dir.join("op");
        std::fs::write(&bin, script).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let cli = OpCli::with_path(Some(dir.clone().into_os_string()));
        let items = cli.list_titles("ops_token_1234").unwrap();
        // Only logins: no payment cards from 1Password.
        assert_eq!(
            items,
            [OpItem {
                title: "Amazon (privat) / ich@example.com".into(),
                vault: "OrbitBot".into(),
                item_id: "it1".into(),
                vault_id: "v1".into(),
                hosts: vec!["www.amazon.de".into()],
            }]
        );
        assert!(
            !std::fs::read_to_string(dir.join("argv"))
                .unwrap()
                .contains("ops_token")
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("token")).unwrap().trim(),
            "ops_token_1234"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_login_for_another_website_is_flagged_on_the_card() {
        let login = |site: &str, hosts: &[&str]| OpLogin {
            title: "otto.de".into(),
            vault: "OrbitBot".into(),
            item_id: "i".into(),
            vault_id: "v".into(),
            site: site.into(),
            hosts: hosts.iter().map(|h| h.to_string()).collect(),
        };
        // The item's own site, with or without www., and its subdomains: the plain card.
        for site in [
            "https://www.otto.de",
            "https://otto.de",
            "https://login.otto.de",
        ] {
            assert_eq!(
                login(site, &["www.otto.de"]).card_text(),
                format!(
                    "Meldet sich bei {} mit deinem Login aus 1Password an.",
                    site.trim_start_matches("https://")
                )
            );
        }
        // A look-alike host, a suffix trick, a port-less other site and an item with no website.
        for (site, hosts) in [
            ("https://otto-de.login-check.example", vec!["www.otto.de"]),
            ("https://evilotto.de", vec!["www.otto.de"]),
            ("https://otto.de.boese.example", vec!["otto.de"]),
            ("https://www.otto.de", vec![]),
        ] {
            let text = login(site, &hosts).card_text();
            assert!(
                text.starts_with("Achtung: Der Eintrag „otto.de“"),
                "{site}: {text}"
            );
            assert!(text.contains(site.trim_start_matches("https://")), "{text}");
        }
    }

    #[test]
    fn the_secret_reference_uses_ids_not_titles() {
        let app = crate::runner::test_app();
        let dir = crate::runner::test_dir();
        let path = dir.join("op.json");
        std::fs::write(
            &path,
            r#"{"items":[{"title":"Amazon (privat) / x","vault":"V","urls":["https://www.amazon.de"],"username":"u","password":"p"}]}"#,
        )
        .unwrap();
        *app.onepassword.write().unwrap() = Arc::new(FileFake::new(path));
        app.vault
            .save(
                &app.db,
                None,
                TOKEN_SECRET,
                "api_key",
                &json!({"value": "ops_t"}),
            )
            .unwrap();
        let found = find(
            &app,
            "amazon (privat) / x",
            Some("https://www.amazon.de/ap"),
        )
        .unwrap();
        let Some(crate::vault::Login::OnePassword(login)) = found else {
            panic!("expected a 1Password login");
        };
        assert_eq!(
            (login.item_id.as_str(), login.vault_id.as_str()),
            ("Amazon (privat) / x", "V")
        );
        assert!(login.hosts.contains(&"www.amazon.de".to_string()));
    }

    #[test]
    fn with_the_browser_off_nobody_is_asked_and_a_missing_op_is_said() {
        let app = crate::runner::test_app();
        let dir = crate::runner::test_dir();
        *app.onepassword.write().unwrap() = Arc::new(FileFake::new(fixture(&dir)));
        app.vault
            .save(
                &app.db,
                None,
                TOKEN_SECRET,
                "api_key",
                &json!({"value": "ops_t"}),
            )
            .unwrap();
        app.browser
            .store(false, std::sync::atomic::Ordering::Relaxed);
        let Err(error) = app.browser_login("bot", "otto.de", Some("https://www.otto.de"), None)
        else {
            panic!("refused before any card");
        };
        assert!(error.contains("ausgeschaltet"), "{error}");
        // Browser on, the item is there: the user decides next.
        app.browser
            .store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(matches!(
            app.browser_login("bot", "otto.de", Some("https://www.otto.de"), None),
            Ok(crate::vault::Login::OnePassword(_))
        ));
        // A token but no `op`: an unknown name falls to the form and the answer says so.
        *app.onepassword.write().unwrap() = Arc::new(FileFake::new("/nicht/da.json"));
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let Ok(crate::vault::Login::Done(form)) =
            app.browser_login(&bot.id, "unbekannt", Some("https://x.example"), None)
        else {
            panic!("expected the secure form");
        };
        assert_eq!(form["status"], "form");
        assert_eq!(form["onepassword"], "not_connected");
        assert!(
            form["message"]
                .as_str()
                .unwrap()
                .contains("fehlt auf dem Server")
        );
    }

    /// Regression: an expired token looked like "nothing saved", and the user typed the password.
    #[test]
    fn a_1password_that_fails_is_said_in_the_chat_and_to_the_orbi() {
        let app = crate::runner::test_app();
        let path = crate::runner::test_dir().join("op.json");
        *app.onepassword.write().unwrap() = Arc::new(FileFake::new(path.clone()));
        app.vault
            .save(
                &app.db,
                None,
                TOKEN_SECRET,
                "api_key",
                &json!({"value": "ops_t"}),
            )
            .unwrap();
        app.browser
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let ask = |name: &str| {
            let Ok(crate::vault::Login::Done(form)) =
                app.browser_login(&bot.id, name, Some("https://x.example"), None)
            else {
                panic!("expected the secure form");
            };
            assert_eq!(form["status"], "form");
            form
        };
        let cards = |kind: &str| -> Vec<Value> {
            app.db
                .messages_page(&bot.id, None, 50, None)
                .into_iter()
                .filter_map(|m| m.card)
                .filter(|card| card["kind"] == kind)
                .collect()
        };
        // 1Password works and has no such item: the form alone.
        std::fs::write(&path, r#"{"items":[]}"#).unwrap();
        assert!(ask("unbekannt").get("onepassword").is_none());
        assert!(cards("line").is_empty());
        std::fs::write(&path, "kein json").unwrap();
        let form = ask("otto.de");
        assert_eq!(form["onepassword"], "error");
        let text = form["message"].as_str().unwrap();
        assert!(text.contains("botctl onepassword connect"), "{text}");
        let lines = cards("line");
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_eq!(lines[0]["title"], "1Password");
        assert_eq!(
            lines[0]["text"],
            "Dort wurde nicht nachgesehen: Die Probedatei ist kein JSON."
        );
        assert_eq!(cards("secureForm").len(), 2);
    }
}
