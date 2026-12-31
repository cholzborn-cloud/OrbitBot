use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha1::Sha1;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::RwLock;
use std::time::{Duration, Instant};

use crate::browser_form::{self, Credentials, Driver, End, OrbiBrowser};
use crate::db::{Db, Report, VaultEntry};
use crate::onepassword::OpError;

const KINDS: [&str; 5] = ["login", "api_key", "payment_card", "note", "address"];

/// What a card entry keeps. The security code is optional and stays encrypted like the rest (ADR 31, 0.5.15).
const CARD_FIELDS: &[&str] = &["number", "holder", "expiry", "cvc"];

/// The meta key of the address used for purchases without asking (ADR 31 D4).
pub const DEFAULT_ADDRESS: &str = "vault.defaultAddress";
/// The value of [`DEFAULT_ADDRESS`] while the only saved address belongs to a present: the next
/// purchase does not take it by itself.
pub const NO_DEFAULT_ADDRESS: &str = "-";
/// The payment card the pay card offers first: the one last paid with or saved.
pub const DEFAULT_CARD: &str = "vault.defaultCard";

pub struct Vault {
    data_dir: PathBuf,
    /// `ORBITBOT_VAULT_KEY`; empty: the key lies in `vault.key`.
    configured: String,
    /// `None` while the vault cannot be read (`unlock`): everything but the vault goes on.
    key: RwLock<Option<[u8; 32]>>,
    values: RwLock<Vec<String>>,
    /// Values read from 1Password for one login (step 7, D13): masked like vault values, but
    /// only until their deadline, 10 minutes after they were read. Never written anywhere.
    temp: RwLock<Vec<(Instant, String)>>,
}

/// How long a value read from 1Password stays in the mask set.
pub const TEMP_MASK_TTL: Duration = Duration::from_secs(10 * 60);

impl Vault {
    pub fn open(data_dir: &Path, configured: &str, db: &Db) -> Result<Self, String> {
        let vault = Self {
            data_dir: data_dir.to_path_buf(),
            configured: configured.trim().into(),
            key: RwLock::new(None),
            values: RwLock::new(Vec::new()),
            temp: RwLock::new(Vec::new()),
        };
        vault.refresh_values(db)?;
        Ok(vault)
    }

    /// Finds the key of the vault unless it has one. A key that opens none of the entries is not
    /// taken: what was saved with it would be lost once the right one is back. Tried again with
    /// every save and delete, so a vault whose last lost entry is deleted can be used again.
    fn unlock(&self, db: &Db) {
        // Held to the end: two saves at once must not both make a key.
        let mut key = self.key.write().unwrap_or_else(|error| error.into_inner());
        if key.is_some() {
            return;
        }
        // Only a vault known to be empty may get a new key.
        let empty = db
            .conn()
            .query_row(
                "SELECT NOT EXISTS (SELECT 1 FROM vault_entries)",
                [],
                |row| row.get::<_, bool>(0),
            )
            .unwrap_or(false);
        let found = if self.configured.is_empty() {
            key_file(&self.data_dir, empty)
        } else {
            parse_key(&self.configured).map_err(|error| format!("ORBITBOT_VAULT_KEY {error}"))
        };
        let fits = |key: &[u8; 32]| {
            empty
                || db
                    .vault_entries()
                    .iter()
                    .any(|entry| open_entry(key, entry).is_ok())
        };
        match found {
            Ok(found) if fits(&found) => *key = Some(found),
            Ok(_) => warn!("vault", "{UNREADABLE} The key opens none of the entries."),
            Err(why) => warn!("vault", "{UNREADABLE} {why}"),
        }
    }

    fn key(&self) -> Result<[u8; 32], String> {
        self.key
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .ok_or_else(|| UNREADABLE.to_string())
    }

    fn encrypt(&self, values: &Value) -> Result<(Vec<u8>, Vec<u8>), String> {
        let nonce = crate::random_bytes(24);
        let ciphertext = XChaCha20Poly1305::new((&self.key()?).into())
            .encrypt(XNonce::from_slice(&nonce), values.to_string().as_bytes())
            .map_err(|_| "Could not encrypt the vault entry".to_string())?;
        Ok((ciphertext, nonce))
    }

    fn decrypt(&self, entry: &VaultEntry) -> Result<Value, String> {
        let mut values = self.decrypt_payload(entry)?;
        // Other card values of an old entry (a `cvv` copy) are never read.
        if entry.kind == "payment_card"
            && let Some(fields) = values.as_object_mut()
        {
            fields.retain(|key, _| CARD_FIELDS.contains(&key.as_str()));
        }
        Ok(values)
    }

    fn decrypt_payload(&self, entry: &VaultEntry) -> Result<Value, String> {
        open_entry(&self.key()?, entry)
    }

    fn refresh_values(&self, db: &Db) -> Result<(), String> {
        self.unlock(db);
        let mut values = Vec::new();
        for entry in db.vault_entries() {
            // One that cannot be read stays as it is and is shown as such; the others go on.
            match self.decrypt(&entry) {
                Ok(fields) => collect_entry_values(&entry.kind, &fields, &mut values),
                Err(why) => warn!("vault", "Entry {}: {why}", entry.id),
            }
        }
        values.sort_by_key(|value| std::cmp::Reverse(value.len()));
        values.dedup();
        *self
            .values
            .write()
            .unwrap_or_else(|error| error.into_inner()) = values;
        Ok(())
    }

    pub fn mask(&self, text: &str) -> String {
        self.mask_at(text, Instant::now())
    }

    /// `mask`, as of `now`: values of the temporary set past their deadline no longer count.
    pub fn mask_at(&self, text: &str, now: Instant) -> String {
        let mut all: Vec<String> = self
            .temp
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .filter(|(deadline, _)| *deadline > now)
            .map(|(_, value)| value.clone())
            .collect();
        all.extend(
            self.values
                .read()
                .unwrap_or_else(|error| error.into_inner())
                .iter()
                .cloned(),
        );
        // Every hit of every value over both sets is found in the original text before anything is
        // replaced: masking one value first would break the match of a value that overlaps it (a
        // vault key inside a 1Password password, or two that share a few letters) and leave the
        // rest of it readable.
        let mut hits: Vec<(usize, usize)> = Vec::new();
        for value in all.iter().filter(|value| value.chars().count() >= 4) {
            let mut from = 0;
            while let Some(offset) = text[from..].find(value.as_str()) {
                let start = from + offset;
                hits.push((start, start + value.len()));
                // The next hit may start inside this one ("aaaa" twice in "aaaaa").
                from = start + text[start..].chars().next().map_or(1, char::len_utf8);
            }
        }
        // Tokens of a Claude account by their form: Claude Code keeps them itself (ADR 37), so their
        // values are not known here, but an Orbi can read them and print them.
        for kind in ["sk-ant-oat", "sk-ant-ort"] {
            for (start, _) in text.match_indices(kind) {
                let rest = &text[start..];
                let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && !"-_".contains(c));
                let len = end.unwrap_or(rest.len());
                if len > kind.len() + 4 {
                    hits.push((start, start + len));
                }
            }
        }
        hits.extend(card_codes(text));
        if hits.is_empty() {
            return text.to_string();
        }
        hits.sort_unstable();
        // Overlapping or touching hits become one masked stretch.
        let mut merged: Vec<(usize, usize)> = Vec::new();
        for (start, end) in hits {
            match merged.last_mut() {
                Some(last) if start <= last.1 => last.1 = last.1.max(end),
                _ => merged.push((start, end)),
            }
        }
        let mut masked = String::with_capacity(text.len());
        let mut done = 0;
        for (start, end) in merged {
            masked.push_str(&text[done..start]);
            masked.push_str("••••••");
            done = end;
        }
        masked.push_str(&text[done..]);
        masked
    }

    /// Puts a value read from 1Password into the temporary mask set until `now` plus 10 minutes.
    pub fn add_temp_mask_at(&self, value: &str, now: Instant) {
        self.expire_temp_masks_at(now);
        let mut temp = self.temp.write().unwrap_or_else(|error| error.into_inner());
        temp.retain(|(_, known)| known != value);
        if !value.is_empty() {
            temp.push((now + TEMP_MASK_TTL, value.to_string()));
        }
    }

    pub fn add_temp_mask(&self, value: &str) {
        self.add_temp_mask_at(value, Instant::now());
    }

    /// Drops the values of the temporary set whose deadline has passed.
    pub fn expire_temp_masks_at(&self, now: Instant) {
        self.temp
            .write()
            .unwrap_or_else(|error| error.into_inner())
            .retain(|(deadline, _)| *deadline > now);
    }

    /// How many values the temporary set holds (used by tests). Not test-only on purpose: the
    /// English-coverage unit test cuts this file at its first test attribute, so nothing
    /// above the tests module may carry one.
    #[allow(dead_code)]
    pub fn temp_mask_count(&self) -> usize {
        self.temp
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .len()
    }

    pub fn mask_json(&self, value: &Value) -> Value {
        match value {
            Value::String(text) => json!(self.mask(text)),
            Value::Array(values) => {
                Value::Array(values.iter().map(|v| self.mask_json(v)).collect())
            }
            Value::Object(values) => Value::Object(
                values
                    .iter()
                    .map(|(key, value)| (key.clone(), self.mask_json(value)))
                    .collect(),
            ),
            _ => value.clone(),
        }
    }

    /// Saves a user or Orbi secret. Reserved program-key names are refused here, for a new
    /// name and for an entry that already has one; only `set_program_key` may write them.
    pub fn save(
        &self,
        db: &Db,
        id: Option<&str>,
        name: &str,
        kind: &str,
        update: &Value,
    ) -> Result<VaultEntry, String> {
        let existing_name = id.and_then(|id| db.vault_entry(id)).map(|entry| entry.name);
        for name in std::iter::once(name).chain(existing_name.as_deref()) {
            reject_reserved(name)?;
        }
        self.store(db, id, name, kind, update)
    }

    fn store(
        &self,
        db: &Db,
        id: Option<&str>,
        name: &str,
        kind: &str,
        update: &Value,
    ) -> Result<VaultEntry, String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 100 {
            return Err("A secret name with 1 to 100 characters is required".into());
        }
        if !KINDS.contains(&kind) {
            return Err("Secret kind must be login, api_key, payment_card, note or address".into());
        }
        let update = update
            .as_object()
            .ok_or_else(|| "values must be an object".to_string())?;
        // `null` removes a stored field (the app clears an optional address field this way); an
        // empty text keeps the stored value, so a masked field left empty stays unchanged.
        if update
            .values()
            .any(|value| !value.is_string() && !value.is_null())
        {
            return Err("Every vault value must be text".into());
        }
        self.unlock(db);
        let existing = id.and_then(|id| db.vault_entry(id));
        if id.is_some() && existing.is_none() {
            return Err("Secret not found".into());
        }
        if db
            .vault_entry_by_name(name)
            .is_some_and(|entry| Some(entry.id.as_str()) != id)
        {
            return Err(NAME_TAKEN.into());
        }
        let mut values = existing
            .as_ref()
            .map(|entry| self.decrypt(entry))
            .transpose()?
            .unwrap_or_else(|| json!({}));
        let object = values.as_object_mut().expect("vault payload is an object");
        for (key, value) in update {
            let Some(text) = value.as_str() else {
                object.remove(key);
                continue;
            };
            // Copied text brings a space or a line break along, and websites and services refuse the
            // value with it. A password may have one on purpose, a note keeps its form.
            let as_typed =
                kind == "note" || (kind == "login" && matches!(key.as_str(), "password" | "value"));
            let text = if as_typed { text } else { text.trim() };
            let mut text = text.to_string();
            if matches!(key.as_str(), "url" | "sites") {
                text = clean_site_text(&text);
            }
            if text.is_empty() && id.is_some() {
                continue;
            }
            // Never repeats the value.
            if kind == "payment_card"
                && key == "cvc"
                && !text.is_empty()
                && !((3..=4).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit()))
            {
                return Err("The security code has 3 or 4 digits".into());
            }
            // Only what is new: an entry saved before stays usable and editable.
            if kind == "login" && !text.is_empty() && object.get(key) != Some(&json!(text)) {
                check_login_value(key, &text)?;
            }
            object.insert(key.clone(), json!(text));
        }
        // Filter after merging so an old client or a partial edit cannot persist anything else.
        if kind == "payment_card" {
            object.retain(|key, _| CARD_FIELDS.contains(&key.as_str()));
        }
        object.retain(|_, value| value.as_str().is_some_and(|value| !value.is_empty()));
        if object.is_empty() {
            return Err("At least one secret value is required".into());
        }
        let (ciphertext, nonce) = self.encrypt(&values)?;
        let now = crate::db::now();
        let entry = VaultEntry {
            id: existing
                .as_ref()
                .map(|entry| entry.id.clone())
                .unwrap_or_else(crate::short_id),
            name: name.into(),
            kind: kind.into(),
            ciphertext,
            nonce,
            created_at: existing.as_ref().map_or(now, |entry| entry.created_at),
            updated_at: now,
        };
        db.put_vault_entry(&entry)?;
        self.refresh_values(db)?;
        Ok(entry)
    }

    /// Adds a website to a login entry's allowed sites ("Immer erlauben").
    pub fn add_site(&self, db: &Db, id: &str, site: &str) -> Result<VaultEntry, String> {
        let entry = db.vault_entry(id).ok_or("Secret not found")?;
        let site = site_of(site).ok_or("The site must be a web address")?;
        let values = self.decrypt(&entry)?;
        let mut sites: Vec<String> = values["sites"]
            .as_str()
            .unwrap_or("")
            .split([',', '\n'])
            .map(str::trim)
            .filter(|site| !site.is_empty())
            .map(String::from)
            .collect();
        if !sites
            .iter()
            .any(|known| site_of(known).as_deref() == Some(&site))
        {
            sites.push(site);
        }
        self.save(
            db,
            Some(id),
            &entry.name,
            &entry.kind,
            &json!({"sites": sites.join(", ")}),
        )
    }

    pub fn delete(&self, db: &Db, id: &str) -> Result<(), String> {
        if !db.delete_vault_entry(id)? {
            return Err("Secret not found".into());
        }
        self.refresh_values(db)
    }

    pub fn values(&self, entry: &VaultEntry) -> Result<Value, String> {
        self.decrypt(entry)
    }

    /// What may be shown about an entry without opening it: an address's name, zip, city and country
    /// (never street, phone or email); a card's holder, last four digits, scheme (`brand`, from the
    /// first digits) and whether a security code is stored (`hasCvc`), never the number, expiry or CVC. `None` for
    /// anything else, or an entry that does not exist.
    pub fn public_facts(&self, db: &Db, id: &str) -> Option<Value> {
        let entry = db.vault_entry(id)?;
        let values = self.decrypt(&entry).ok()?;
        let text = |key: &str| values[key].as_str().unwrap_or_default().trim().to_string();
        match entry.kind.as_str() {
            "address" => Some(json!({
                "kind": "address", "label": entry.name,
                "name": text("name"), "zip": text("zip"), "city": text("city"), "country": text("country"),
            })),
            "payment_card" => {
                let digits: String = text("number")
                    .chars()
                    .filter(char::is_ascii_digit)
                    .collect();
                let last4 = digits
                    .chars()
                    .skip(digits.chars().count().saturating_sub(4))
                    .collect::<String>();
                Some(
                    json!({ "kind": "payment_card", "label": entry.name, "holder": text("holder"), "last4": last4, "brand": card_scheme(&digits), "hasCvc": !text("cvc").is_empty() }),
                )
            }
            _ => None,
        }
    }

    pub fn value_by_name(&self, db: &Db, name: &str, field: &str) -> Result<String, String> {
        let entry = db
            .vault_entry_by_name(name)
            .ok_or_else(|| format!("Secret {name} not found"))?;
        self.decrypt(&entry)?[field]
            .as_str()
            .map(String::from)
            .ok_or_else(|| format!("Secret {name} has no {field} value"))
    }

    fn env_value(&self, entry: &VaultEntry) -> Result<String, String> {
        let values = self.decrypt(entry)?;
        ["value", "password", "token", "apiKey"]
            .iter()
            .find_map(|field| values[*field].as_str().map(String::from))
            .ok_or_else(|| {
                format!(
                    "Secret {} cannot be used as an environment value",
                    entry.name
                )
            })
    }

    fn totp(&self, entry: &VaultEntry) -> Result<String, String> {
        let values = self.decrypt(entry)?;
        let seed = values["totp"]
            .as_str()
            .or_else(|| values["totpSeed"].as_str())
            .ok_or_else(|| format!("Secret {} has no TOTP seed", entry.name))?;
        let key = decode_base32(seed)?;
        let counter = (chrono::Utc::now().timestamp().max(0) / 30) as u64;
        let mut mac = <Hmac<Sha1> as Mac>::new_from_slice(&key)
            .map_err(|_| "Invalid TOTP seed".to_string())?;
        mac.update(&counter.to_be_bytes());
        let digest = mac.finalize().into_bytes();
        let offset = (digest[19] & 0x0f) as usize;
        let number = (u32::from_be_bytes([
            digest[offset] & 0x7f,
            digest[offset + 1],
            digest[offset + 2],
            digest[offset + 3],
        ]) % 1_000_000) as u64;
        Ok(format!("{number:06}"))
    }
}

/// A secret command keeps at most this much output, and runs at most this long.
const SECRET_RUN_LIMIT: usize = 1_000_000;
const SECRET_RUN_TIMEOUT: Duration = Duration::from_secs(8 * 60); // under BOTCTL_WAIT

/// Runs `command` in its own process group, keeps the first `limit` bytes of stdout and
/// stderr (the rest is read and dropped so the child never blocks), and kills the group
/// when it runs longer than `timeout`.
fn run_capped(
    command: &mut std::process::Command,
    limit: usize,
    timeout: Duration,
) -> Result<(std::process::ExitStatus, String), String> {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|error| format!("Could not start secret command: {error}"))?;
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut kept = Vec::new();
            if let Some(mut pipe) = pipe {
                let mut buffer = [0u8; 8192];
                while let Ok(count) = pipe.read(&mut buffer) {
                    if count == 0 {
                        break;
                    }
                    let room = limit.saturating_sub(kept.len()).min(count);
                    kept.extend_from_slice(&buffer[..room]);
                }
            }
            let _ = sender.send(kept);
        });
        receiver
    };
    let out = read(child.stdout.take().map(|pipe| Box::new(pipe) as _));
    let err = read(child.stderr.take().map(|pipe| Box::new(pipe) as _));
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                let _ = std::process::Command::new("kill")
                    .args(["-KILL", "--", &format!("-{}", child.id())])
                    .stderr(Stdio::null())
                    .status();
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "Der Befehl lief länger als {} Sekunden und wurde gestoppt.",
                    timeout.as_secs()
                ));
            }
            Err(error) => {
                return Err(format!(
                    "Der Befehl mit dem Geheimnis ist fehlgeschlagen: {error}"
                ));
            }
        }
    };
    // A background child that inherited stdout/stderr would keep the pipes open for ever.
    // The command is over: stop whatever is left of its group before reading the end.
    let _ = std::process::Command::new("kill")
        .args(["-KILL", "--", &format!("-{}", child.id())])
        .stderr(Stdio::null())
        .status();
    // A child that left the group (`setsid`) can still hold the pipes: wait for the end of
    // the output only as long as the deadline allows (at least a moment), then go on with
    // what was read. The reader threads end by themselves when the pipes close.
    let wait = deadline
        .saturating_duration_since(Instant::now())
        .max(Duration::from_secs(1));
    let until = Instant::now() + wait;
    let mut text = String::new();
    let mut cut_off = false;
    for receiver in [out, err] {
        match receiver.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(bytes) => text.push_str(&String::from_utf8_lossy(&bytes)),
            Err(_) => cut_off = true,
        }
    }
    if cut_off {
        text.push_str("\n[Ausgabe unvollständig: ein Hintergrundprozess hält die Ausgabe offen]");
    }
    if text.len() >= limit {
        text.push_str("\n[Ausgabe gekürzt]");
    }
    Ok((status, text))
}

impl crate::runner::App {
    /// Secrets only the server itself uses: program keys, the Composio key, those named in MCP
    /// server headers and those the settings made for one ("MCP <name>", also after the server is
    /// removed or renamed). In an Orbi's hands they would go around every plugin approval.
    /// Names compare like `vault_entry_by_name` (without case).
    pub fn is_server_secret(&self, name: &str) -> bool {
        let name = name.trim();
        is_program_key(name)
            || is_step7_reserved(name)
            || name.eq_ignore_ascii_case("composio")
            || name
                .get(..4)
                .is_some_and(|start| start.eq_ignore_ascii_case("mcp "))
            || self.db.mcp_servers().iter().any(|server| {
                server
                    .headers
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|header| {
                        header["secret"]
                            .as_str()
                            .is_some_and(|secret| secret.trim().eq_ignore_ascii_case(name))
                    })
            })
    }

    fn reject_server_secret(&self, name: &str) -> Result<(), String> {
        reject_reserved(name)?;
        if self.is_server_secret(name) {
            return Err(
                "Dieses Geheimnis benutzt nur OrbitBot selbst. Nutze das Plugin statt des Schlüssels.".into(),
            );
        }
        Ok(())
    }

    pub fn secret_run(
        &self,
        bot_id: &str,
        name: &str,
        env: &str,
        command: &[String],
    ) -> Result<Value, String> {
        self.reject_server_secret(name)?;
        let Some(entry) = self.db.vault_entry_by_name(name) else {
            return self.secret_form(bot_id, name, "api_key");
        };
        // A website password goes into that website only; `browser_login` asks before another one.
        if entry.kind == "login" {
            return Err(format!(
                "„{name}“ ist ein Website-Login. Trag ihn mit `botctl browser login {name} --url <seite>` ein."
            ));
        }
        if !valid_env(env) || command.is_empty() {
            return Err("A safe environment name and a command are required".into());
        }
        let secret = self.vault.env_value(&entry)?;
        let run_for = self.pc.is_isolated().then_some(bot_id);
        let mut process =
            self.pc
                .command(&command[0], &command[1..], &[(env.into(), secret)], run_for);
        let (status, text) = run_capped(&mut process, SECRET_RUN_LIMIT, SECRET_RUN_TIMEOUT)?;
        let text = self.vault.mask(&text);
        if status.success() {
            Ok(json!({"status":"done", "output":text}))
        } else {
            Err(if text.trim().is_empty() {
                format!("Der Befehl mit „{name}“ ist mit {status} beendet.")
            } else {
                text
            })
        }
    }

    pub fn secret_totp(&self, name: &str) -> Result<Value, String> {
        self.reject_server_secret(name)?;
        let entry = self
            .db
            .vault_entry_by_name(name)
            .ok_or_else(|| format!("Für „{name}“ ist nichts gespeichert."))?;
        Ok(json!({"status":"done", "code":self.vault.totp(&entry)?}))
    }

    /// Fills a saved login into the Orbi's browser. A website that is neither the saved
    /// one nor in the entry's allowed sites returns `Login::Foreign` so the user can decide,
    /// unless it is `allowed_once`, the site they just allowed. That also holds for the page
    /// the browser really ends up on after a redirect.
    #[cfg(test)]
    pub fn browser_login(
        &self,
        bot_id: &str,
        name: &str,
        url: Option<&str>,
        allowed_once: Option<&str>,
    ) -> Result<Login, String> {
        self.browser_login_with(bot_id, name, url, allowed_once, &[])
    }

    /// `browser_login` with extra fields the Orbi needs on the card (only `totp` is allowed).
    pub fn browser_login_with(
        &self,
        bot_id: &str,
        name: &str,
        url: Option<&str>,
        allowed_once: Option<&str>,
        fields: &[String],
    ) -> Result<Login, String> {
        let turn = self.current_turn(bot_id); // first: the reading below takes time
        self.reject_server_secret(name)?;
        // The browser must be on before anybody is asked for a login that could not be filled.
        if !self.browser() {
            return Err(match self.pc.browser_missing() {
                Some("chrome") => "Dafür fehlt Google Chrome auf deinem Mac. Installiere Google Chrome und versuch es noch einmal.",
                Some(_) => "Der Browser wird gerade eingerichtet. Versuch es in einer Minute noch einmal.",
                None => "Der Browser ist auf diesem Computer ausgeschaltet.",
            }
            .into());
        }
        // Lookup order: the OrbitBot vault, then 1Password, then the secure form.
        let Some(entry) = self.db.vault_entry_by_name(name) else {
            let unasked = match self.onepassword_titles() {
                Ok(items) => match crate::onepassword::login_for(items, name, url)? {
                    Some(found) => return Ok(found),
                    None => None,
                },
                Err(error) => Some(error),
            };
            // An expired token or a silent 1Password: the user reads it above the form, before they
            // type a password that 1Password may have.
            if let Some(OpError::Failed(why)) = &unasked {
                let text = format!("Dort wurde nicht nachgesehen: {}", self.vault.mask(why));
                let _ = self.add_card(
                    bot_id,
                    json!({"kind":"line", "icon":"alert", "title":"1Password", "text":text}),
                );
            }
            // The website is bound on the server: the form asks for the e-mail and the password only.
            let mut extra = json!({});
            if let Some(site) = url.and_then(site_of) {
                extra["site"] = json!(site);
            }
            let wanted: Vec<&str> = fields
                .iter()
                .map(String::as_str)
                .filter(|field| *field == "totp")
                .collect();
            if !wanted.is_empty() {
                extra["extraFields"] = json!(wanted);
            }
            let mut form = self.secret_form_with(bot_id, name, "login", extra)?;
            // A token is saved, but 1Password could not be asked.
            let note = unasked.map(|error| match error {
                OpError::NotConnected => (
                    "not_connected",
                    "Programm 1Password fehlt auf dem Server, darum wurde dort nicht nachgesehen.",
                ),
                OpError::Failed(_) => (
                    "error",
                    "1Password hat einen Fehler gemeldet, darum wurde dort nicht nachgesehen; der Nutzer sieht das im Chat. Ist der Schlüssel abgelaufen, zeigt `botctl onepassword connect` die Karte für einen neuen.",
                ),
            });
            if let Some((state, note)) = note {
                form["onepassword"] = json!(state);
                form["message"] = json!(format!(
                    "{} {note}",
                    form["message"].as_str().unwrap_or_default()
                ));
            }
            return Ok(Login::Done(form));
        };
        let values = self.vault.values(&entry)?;
        let username = values["username"].as_str().unwrap_or("");
        let password = values["password"]
            .as_str()
            .or_else(|| values["value"].as_str())
            .ok_or_else(|| format!("Für „{name}“ ist kein Passwort gespeichert."))?;
        let saved = match values["url"].as_str().filter(|url| !url.is_empty()) {
            Some(saved) => saved.to_string(),
            // An entry without a website gets it on its first use, but only after the user said yes
            // on the foreign-site card (or allowed this site for the entry before).
            None => {
                let site = url.and_then(site_of).ok_or_else(|| {
                    format!(
                        "Für „{name}“ ist noch keine Website gespeichert. Nenne die Seite mit `botctl browser login {name} --url <seite>`; der Nutzer bestätigt sie einmal."
                    )
                })?;
                let known = allowed_once.and_then(site_of).as_deref() == Some(site.as_str())
                    || values["sites"]
                        .as_str()
                        .unwrap_or("")
                        .split([',', '\n'])
                        .filter_map(site_of)
                        .any(|known| known == site);
                if !known {
                    return Ok(Login::Foreign {
                        entry_id: entry.id,
                        site,
                    });
                }
                self.vault.save(
                    &self.db,
                    Some(&entry.id),
                    &entry.name,
                    &entry.kind,
                    &json!({"url": site}),
                )?;
                site
            }
        };
        let saved = saved.as_str();
        let sites = format!(
            "{}\n{}",
            values["sites"].as_str().unwrap_or(""),
            allowed_once.unwrap_or("")
        );
        let url = match login_url(saved, &sites, url)? {
            LoginSite::Allowed(url) => url,
            LoginSite::Foreign { site } => {
                return Ok(Login::Foreign {
                    entry_id: entry.id,
                    site,
                });
            }
        };
        let login = self.fill_login(
            &OrbiBrowser::in_turn(self, bot_id, turn),
            &entry,
            (username, password),
            (saved, sites),
            &url,
        )?;
        if let Login::Done(answer) = &login {
            self.keep_page_for_code(bot_id, answer);
        }
        Ok(login)
    }

    /// The Orbi asks the user for the code and ends its turn (`login_answer`): the page has to be there
    /// when the answer comes.
    pub fn keep_page_for_code(&self, bot_id: &str, answer: &Value) {
        if answer["status"] == "needs_code" {
            self.pc.wait_for_user(bot_id);
        }
    }

    /// The host of a saved login that would be filled on its own site: `None` for another entry,
    /// an unsaved site or a foreign page (those have their own way).
    pub fn own_login_host(&self, name: &str, url: Option<&str>) -> Option<String> {
        let entry = self.db.vault_entry_by_name(name)?;
        if entry.kind != "login" {
            return None;
        }
        let values = self.vault.values(&entry).ok()?;
        let saved = values["url"].as_str().filter(|url| !url.is_empty())?;
        match login_url(saved, values["sites"].as_str().unwrap_or(""), url).ok()? {
            LoginSite::Allowed(url) => Some(host_of(&url)),
            LoginSite::Foreign { .. } => None,
        }
    }

    /// Opens `url`, fills the login of `entry` and sends it (`browser_form::login`).
    fn fill_login(
        &self,
        driver: &dyn Driver,
        entry: &VaultEntry,
        (username, password): (&str, &str),
        (saved, sites): (&str, String),
        url: &str,
    ) -> Result<Login, String> {
        browser_form::open(driver, url)?;
        // A redirect to another host, also the saved page's own to its sign-on service, is
        // `Foreign` like any other: the user sees the card, "Immer erlauben" keeps the host.
        let end = browser_form::login(
            driver,
            &Credentials {
                username,
                password,
                code: &|| self.vault.totp(entry).ok(),
            },
            &|page| {
                !matches!(
                    login_url(saved, &sites, Some(page)),
                    Ok(LoginSite::Allowed(_))
                )
            },
        )?;
        Ok(match end {
            End::Foreign(page) => Login::Foreign {
                entry_id: entry.id.clone(),
                site: site_of(&page).ok_or("Der Browser zeigt keine Webseite.")?,
            },
            end => Login::Done(login_answer(&end, &entry.name, self.pc.has_live_screen())),
        })
    }

    /// Runs `agent-browser args` for an Orbi and returns its output; failures are masked.
    pub(crate) fn browser_run(
        &self,
        run_for: Option<&str>,
        args: &[String],
    ) -> Result<String, String> {
        let output = self
            .pc
            .command("agent-browser", args, &[], run_for)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("agent-browser: {error}"))?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        } else {
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            Err(self.vault.mask(&text))
        }
    }

    /// The first arguments of every browser call of an Orbi: its profile and its session.
    pub(crate) fn browser_base(&self, bot_id: &str) -> Vec<String> {
        let profile = format!("{}/browser", self.pc.bot_dir(&self.bot_dir(bot_id), bot_id));
        vec![
            "--profile".into(),
            profile,
            "--session".into(),
            format!("orbitbot-{bot_id}"),
        ]
    }

    pub(crate) fn secret_form(
        &self,
        bot_id: &str,
        name: &str,
        kind: &str,
    ) -> Result<Value, String> {
        self.secret_form_with(bot_id, name, kind, json!({}))
    }

    /// A secure form with more server facts on the card (`shop`, `wake`: a purchase waits for it).
    pub(crate) fn secret_form_with(
        &self,
        bot_id: &str,
        name: &str,
        kind: &str,
        extra: Value,
    ) -> Result<Value, String> {
        self.refuse_card_data(kind).map_err(|e| e.error)?;
        let fields: &[&str] = match kind {
            // The website is bound by the server (`site` on the card); more fields only on request.
            "login" => &["username", "password"],
            "payment_card" => CARD_FIELDS,
            "address" => &["name", "street", "zip", "city", "country", "phone", "email"],
            "note" => &["value"],
            _ => &["value"],
        };
        let mut fields: Vec<&str> = fields.to_vec();
        if kind == "login"
            && extra["extraFields"]
                .as_array()
                .is_some_and(|f| f.iter().any(|f| f == "totp"))
        {
            fields.push("totp");
        }
        let mut card = json!({
            "kind":"secureForm",
            "secretName":name,
            "secretKind":kind,
            "fields":fields,
            "status":"pending"
        });
        if let (Value::Object(card), Value::Object(extra)) = (&mut card, extra) {
            for (key, value) in extra {
                if key != "extraFields" {
                    card.entry(key).or_insert(value);
                }
            }
        }
        // The Orbi's own request: its run shows the card, so no closing text follows it.
        self.mark_card(bot_id);
        let message = self.add_card(bot_id, card)?;
        self.replace_older_cards(&message);
        Ok(json!({
            "status":"form",
            "messageId":message.id,
            "message":if matches!(kind, "login" | "api_key") {
                format!("Für „{name}“ ist noch nichts gespeichert. Der Nutzer hat jetzt eine sichere Karte dafür. Beende deinen Turn ohne weitere Nachricht, du wirst geweckt, sobald sie ausgefüllt ist.")
            } else {
                format!("Für „{name}“ ist noch nichts gespeichert. Der Nutzer hat jetzt eine sichere Karte dafür und füllt sie selbst aus.")
            }
        }))
    }

    /// A new secure form or connect card for the same thing (same Orbi, plugin, name, kind, shop,
    /// website and purchase) takes the place of one that is still open: two forms asked for one
    /// address, and the second to be filled could only fail, because the name was taken by then.
    pub(crate) fn replace_older_cards(&self, new: &crate::db::Message) {
        let same = |card: &Value, other: &Value| {
            ["kind", "plugin", "secretName", "secretKind", "shop", "site"]
                .iter()
                .all(|key| card[*key] == other[*key])
                && card["wake"]["idemKey"] == other["wake"]["idemKey"]
        };
        let Some(asked) = new.card.as_ref() else {
            return;
        };
        for mut old in self.db.messages_page(&new.bot_id, Some(new.id), 200, None) {
            let Some(card) = old.card.as_mut() else {
                continue;
            };
            if card["status"] == "pending" && same(card, asked) {
                card["status"] = json!("replaced");
                card["replacedBy"] = json!(new.id);
                if self
                    .db
                    .set_card(old.id, card)
                    .report("replace an older card")
                    .is_some()
                {
                    self.push_message(&old);
                }
            }
        }
    }

    /// The address `id` was saved from a purchase: it is for that order alone. Only the user's own
    /// first address becomes the default; the one that was taken by itself so far stays it.
    pub(crate) fn address_from_purchase(&self, id: &str, gift: bool) {
        let default = self.db.meta(DEFAULT_ADDRESS);
        let others: Vec<String> = self
            .db
            .vault_entries()
            .into_iter()
            .filter(|e| e.kind == "address" && e.id != id)
            .map(|e| e.id)
            .collect();
        let only_presents = default.as_deref() == Some(NO_DEFAULT_ADDRESS);
        let next = match others.as_slice() {
            _ if default.is_some_and(|d| others.contains(&d)) => return,
            [] if gift => NO_DEFAULT_ADDRESS,
            [] => id,
            _ if only_presents && !gift => id,
            [one] if !only_presents => one.as_str(),
            _ => return,
        };
        self.db
            .set_meta(DEFAULT_ADDRESS, next)
            .report("keep the default address");
    }

    pub fn fill_secure_form(
        self: &std::sync::Arc<Self>,
        message_id: i64,
        values: &Value,
    ) -> Result<Value, crate::error::ApiError> {
        use crate::error::ApiError;
        // The user had the form open while the Orbi asked again: what they typed fills the new one.
        let newer = self
            .db
            .message(message_id)
            .and_then(|m| m.card)
            .filter(|card| card["kind"] == "secureForm" && card["status"] == "replaced")
            .and_then(|card| card["replacedBy"].as_i64());
        if let Some(newer) = newer.filter(|id| *id > message_id) {
            return self.fill_secure_form(newer, values);
        }
        let mut message = self
            .db
            .message(message_id)
            .filter(|message| {
                message
                    .card
                    .as_ref()
                    .is_some_and(|card| card["kind"] == "secureForm")
            })
            .ok_or_else(|| "Secure form not found".to_string())?;
        let card = message.card.as_mut().expect("secure form checked");
        if card["status"] != "pending" {
            return Err(ApiError::conflict(
                "form_already_filled",
                "This secure form was already filled",
            ));
        }
        let name = card["secretName"].as_str().unwrap_or_default().to_string();
        let name = name.as_str();
        let kind = card["secretKind"].as_str().unwrap_or("api_key").to_string();
        let kind = kind.as_str();
        self.refuse_card_data(kind)?;
        reject_reserved(name)?;
        // Half an entry would close the card for good and wake the Orbi without the rest.
        let asked = card["fields"].as_array();
        let missing = required_fields(kind).iter().any(|field| {
            asked.is_some_and(|fields| fields.iter().any(|f| f == field))
                && values[*field].as_str().is_none_or(|v| v.trim().is_empty())
        });
        if missing {
            return Err(ApiError::bad(
                "form_incomplete",
                "A required field of the secure form is empty",
            ));
        }
        // The 1Password token is saved over the old one (a revoked or expired token is replaced
        // from the chat); other names stay unique.
        let existing = name
            .eq_ignore_ascii_case(crate::onepassword::TOKEN_SECRET)
            .then(|| self.db.vault_entry_by_name(name).map(|entry| entry.id))
            .flatten();
        // The server binds the website of a login (the form never asks for it).
        let mut values = values.clone();
        if kind == "login"
            && let Some(site) = card["site"].as_str()
            && let Some(object) = values.as_object_mut()
        {
            object.insert("url".into(), json!(site));
        }
        let saved = self
            .vault
            .save(&self.db, existing.as_deref(), name, kind, &values)
            .map_err(|error| {
                // The form has no field for the name: the person has to look into the vault.
                if error == NAME_TAKEN {
                    ApiError::conflict("form_name_taken", error)
                } else {
                    save_error(error)
                }
            })?;
        card["status"] = json!("saved");
        // The app reads the saved values for its summary over `form-values`; none are in the card.
        card["entryId"] = json!(saved.id);
        let wake = card["wake"].clone();
        let login_url = card["site"].as_str().map(String::from);
        self.db.set_card(message.id, card)?;
        self.push_message(&message);
        self.changed("vault");
        if name.eq_ignore_ascii_case(crate::onepassword::TOKEN_SECRET) {
            self.onepassword_after_save(&message.bot_id);
        }
        // A form from a purchase (ADR 31 D5): the Orbi goes on by itself. The user's own first address
        // becomes the default; any other one is for this order alone.
        if let Some(key) = wake["idemKey"].as_str() {
            if kind == "address" {
                self.address_from_purchase(&saved.id, wake["gift"] == true);
            }
            crate::shop::pay_a::wake(
                self,
                &message.bot_id,
                &format!(
                    "{} „{name}“ ist gespeichert.{} Bestell jetzt noch einmal mit demselben idemKey {key} und addressEntry „{name}“.",
                    if kind == "address" {
                        "Die Adresse"
                    } else {
                        "Der Eintrag"
                    },
                    wake["note"]
                        .as_str()
                        .map(|note| format!(" {note}"))
                        .unwrap_or_default()
                ),
            );
        } else if matches!(kind, "login" | "api_key")
            && !name.eq_ignore_ascii_case(crate::onepassword::TOKEN_SECRET)
        {
            // The Orbi ended its turn after the card: it goes on by itself, the user never types "Fertig".
            let text = if kind == "login" {
                let url = login_url
                    .map(|site| format!(" --url {site}"))
                    .unwrap_or_default();
                format!(
                    "Die Zugangsdaten für „{name}“ sind gespeichert. Melde dich jetzt mit `botctl browser login {name}{url}` an und mach mit dem Auftrag weiter. Schick dem Nutzer dein Ergebnis mit `botctl say --final`, sonst sieht er es nicht."
                )
            } else {
                format!(
                    "„{name}“ ist gespeichert. Mach jetzt mit dem Auftrag weiter und schick dem Nutzer dein Ergebnis mit `botctl say --final`, sonst sieht er es nicht."
                )
            };
            crate::shop::pay_a::wake(self, &message.bot_id, &text);
        }
        Ok(json!(message))
    }
}

/// A page address without query and fragment (they can hold tokens such as `?code=`).
fn without_query(url: &str) -> String {
    match reqwest::Url::parse(url) {
        Ok(mut url) => {
            url.set_query(None);
            url.set_fragment(None);
            url.to_string()
        }
        Err(_) => url.split(['?', '#']).next().unwrap_or("").to_string(),
    }
}

/// What the Orbi reads after a login that ended on a page it may sign in to. `live_screen`: the user
/// can take over the Orbi's browser. Without one a handoff is plain text, so nobody could click there.
pub(crate) fn login_answer(end: &End, name: &str, live_screen: bool) -> Value {
    let (status, message) = match end {
        End::Done { page, sure: true } => (
            "done",
            format!(
                "Angemeldet bei „{name}“. Die Seite ist jetzt {}. Mach mit dem Auftrag weiter.",
                without_query(page)
            ),
        ),
        End::Done { page, sure: false } => (
            "done",
            format!(
                "Die Zugangsdaten für „{name}“ sind abgeschickt und das Formular ist weg. Die Seite ist jetzt {}. Schau kurz nach, ob du angemeldet bist, und mach mit dem Auftrag weiter.",
                without_query(page)
            ),
        ),
        End::AlreadyIn(page) => (
            "done",
            format!(
                "Du bist bei „{name}“ schon angemeldet. Die Seite ist {}. Mach mit dem Auftrag weiter.",
                without_query(page)
            ),
        ),
        End::NoForm | End::Foreign(_) => (
            "no_form",
            format!(
                "Auf dieser Seite steht kein Anmeldeformular, es wurde nichts eingetragen. Such mit `botctl browser snapshot` den Weg zur Anmeldung und ruf dann `botctl browser login {name} --url <Adresse der Anmeldeseite>` auf."
            ),
        ),
        End::NeedsUser { .. } if !live_screen => (
            "needs_user",
            "Die Seite verlangt ein Captcha oder einen Passkey, das kannst du nicht ausfüllen, und niemand kann deinen Browser hier übernehmen. Nimm eine andere Seite, wenn es eine gibt. Sonst nenn mit `botctl handoff \"<Adresse und was im eigenen Browser zu tun ist>\"`, was der Nutzer selbst tun kann. Dein Browser sieht davon nichts: Er ist danach nicht angemeldet.".into(),
        ),
        End::NeedsUser { filled: true } => (
            "needs_user",
            "Benutzername und Passwort stehen schon im Formular. Es fehlt nur das Captcha, das kannst du nicht lösen. Übergib den Bildschirm mit `botctl handoff \"Lös bitte das Captcha und klick auf Anmelden.\"`.".into(),
        ),
        End::NeedsUser { filled: false } => (
            "needs_user",
            "Die Seite verlangt ein Captcha oder einen Passkey, das kannst du nicht ausfüllen. Übergib den Bildschirm mit `botctl handoff \"<was genau zu tun ist>\"`.".into(),
        ),
        End::NeedsCode => (
            "needs_code",
            format!(
                "Für „{name}“ braucht die Seite jetzt einen Bestätigungscode. Frag den Nutzer in einem Satz im Chat danach, trag ihn in den Browser ein und mach mit dem Auftrag weiter."
            ),
        ),
        End::NeedsConfirm => (
            "needs_code",
            format!(
                "Die Anmeldung für „{name}“ wartet darauf, dass der Nutzer sie auf seinem Handy bestätigt. Sag ihm das in einem Satz im Chat (steht auf der Seite eine Zahl, nenn sie ihm) und prüf danach die Seite."
            ),
        ),
        End::Refused => (
            "failed",
            format!(
                "Die Seite hat die Anmeldung für „{name}“ nicht angenommen (Passwort oder E-Mail stimmen vermutlich nicht). Sag dem Nutzer in einem Satz im Chat, dass er die Zugangsdaten in den Einstellungen unter „Tresor“ prüfen und ändern kann (liegt der Login in 1Password, dann dort) und das Passwort nicht in den Chat schreiben soll. Versuch es erst wieder, wenn er Bescheid gibt."
            ),
        ),
        End::Stuck => (
            "failed",
            format!(
                "Das Formular für „{name}“ hat nicht reagiert; an den Zugangsdaten liegt es vermutlich nicht. Schau mit `botctl browser snapshot`, was auf der Seite im Weg ist, räum es weg und ruf den Befehl noch einmal auf."
            ),
        ),
    };
    json!({"status": status, "message": message})
}

#[derive(Debug)]
pub enum Login {
    Done(Value),
    Foreign {
        entry_id: String,
        site: String,
    },
    /// The login is in 1Password: the user decides first (card), then `onepassword_login`.
    OnePassword(crate::onepassword::OpLogin),
}

enum LoginSite {
    Allowed(String),
    Foreign { site: String },
}

/// Parses a web address; one without a scheme is read as `https://`. The flag says it had none.
fn parse_site(token: &str) -> Option<(reqwest::Url, bool)> {
    let token = token.trim();
    let bare = !token.contains("://");
    let text = if bare {
        format!("https://{token}")
    } else {
        token.to_string()
    };
    reqwest::Url::parse(&text).ok().map(|url| (url, bare))
}

/// The website text of a login (`url`, `sites`) without what can hold a secret: `user:pw@`, the
/// query and the fragment. Text that is no address, and addresses without those parts, stay as typed.
fn clean_site_text(text: &str) -> String {
    let mut changed = false;
    let cleaned: Vec<String> = text
        .split([',', '\n'])
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(|token| match parse_site(token) {
            Some((mut url, bare))
                if !url.username().is_empty()
                    || url.password().is_some()
                    || url.query().is_some()
                    || url.fragment().is_some() =>
            {
                changed = true;
                let _ = url.set_username("");
                let _ = url.set_password(None);
                url.set_query(None);
                url.set_fragment(None);
                let mut out = url.to_string();
                if url.path() == "/" {
                    out = out.trim_end_matches('/').to_string();
                }
                if bare {
                    out.trim_start_matches("https://").to_string()
                } else {
                    out
                }
            }
            _ => token.to_string(),
        })
        .collect();
    if changed {
        cleaned.join(", ")
    } else {
        text.to_string()
    }
}

/// The parts of a website text that are secrets: the password or token before `@`, the values
/// of the query and the fragment. The rest of the address stays readable in chat.
fn site_secrets(text: &str, output: &mut Vec<String>) {
    for token in text.split([',', '\n', ' ']).filter(|t| !t.is_empty()) {
        let Some((url, _)) = parse_site(token) else {
            continue;
        };
        match url.password() {
            Some(password) if !password.is_empty() => output.push(password.to_string()),
            _ if !url.username().is_empty() && token.contains('@') => {
                output.push(url.username().to_string());
            }
            _ => {}
        }
        output.extend(
            url.query_pairs()
                .map(|(_, v)| v.into_owned())
                .filter(|v| !v.is_empty()),
        );
        if let Some(fragment) = url.fragment().filter(|f| !f.is_empty()) {
            output.push(fragment.to_string());
        }
    }
}

/// The host of a web address without scheme, port, path and "www.": "http://127.0.0.1:4272/x" -> "127.0.0.1".
pub(crate) fn host_of(url: &str) -> String {
    let url = url.trim();
    if let Some(host) = parse_site(url).and_then(|(url, _)| url.host_str().map(str::to_string)) {
        return host.strip_prefix("www.").unwrap_or(&host).to_string();
    }
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let rest = rest.split(['/', '?', '#']).next().unwrap_or("");
    let rest = rest.rsplit('@').next().unwrap_or("");
    let host = match rest.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => rest,
    };
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

/// The name of a login as a person reads it (same rule as `readableSiteName` in
/// `core/secret-fields.js`): a name made from the address ("localhost4271", "www.moodle.schulportal.example") is
/// the host of the saved website, a real word the Orbi chose ("moodle") stays.
pub(crate) fn readable_login_name(name: &str, saved_url: Option<&str>) -> String {
    let given = name.trim();
    let host = saved_url.map(host_of).unwrap_or_default();
    let squash = |text: &str| -> String {
        let lower = text.to_lowercase();
        let lower = lower
            .strip_prefix("https")
            .or(lower.strip_prefix("http"))
            .unwrap_or(&lower);
        let lower = lower.strip_prefix("www").unwrap_or(lower);
        lower.chars().filter(char::is_ascii_alphanumeric).collect()
    };
    let letters = given.chars().take_while(char::is_ascii_alphabetic).count();
    let digits = given.chars().skip(letters).count();
    let numbered =
        letters > 0 && digits >= 3 && given.chars().skip(letters).all(|c| c.is_ascii_digit());
    let from_address = given.contains(['.', ':', '/']) || numbered;
    if !host.is_empty() && (given.is_empty() || from_address || squash(given) == squash(&host)) {
        return host;
    }
    let plain = host_of(given);
    if plain.is_empty() {
        host
    } else if given.contains(['.', ':']) {
        plain
    } else {
        given.to_string()
    }
}

/// "https://host[:port]" of a URL; a bare host like "example.com" counts as https.
pub(crate) fn site_of(url: &str) -> Option<String> {
    let url = url.trim();
    let url = if url.contains("://") {
        url.to_string()
    } else {
        format!("https://{url}")
    };
    let url = reqwest::Url::parse(&url).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.origin().ascii_serialization())
}

/// The login page: the saved website by default. A page the Orbi names is allowed when
/// its scheme, host and port match the saved website or one of the allowed `sites`
/// (comma or line separated); any other page is `Foreign` and needs the user's OK. An address
/// without a scheme counts as https, like where it is saved (`check_login_value`).
fn login_url(saved: &str, sites: &str, requested: Option<&str>) -> Result<LoginSite, String> {
    let (saved, _) = parse_site(saved).ok_or("The saved website is not a valid URL")?;
    let Some(requested) = requested.filter(|url| !url.trim().is_empty()) else {
        return Ok(LoginSite::Allowed(saved.to_string()));
    };
    let url = parse_site(requested)
        .map(|(url, _)| url)
        .filter(|url| matches!(url.scheme(), "http" | "https"))
        .ok_or("The login URL must be a web address")?;
    let site = url.origin().ascii_serialization();
    let allowed = site == saved.origin().ascii_serialization()
        || sites
            .split([',', '\n'])
            .filter_map(site_of)
            .any(|allowed| allowed == site);
    Ok(if allowed {
        LoginSite::Allowed(url.to_string())
    } else {
        LoginSite::Foreign { site }
    })
}

fn open_entry(key: &[u8; 32], entry: &VaultEntry) -> Result<Value, String> {
    if entry.nonce.len() != 24 {
        return Err("Invalid vault nonce".into());
    }
    let plaintext = XChaCha20Poly1305::new(key.into())
        .decrypt(
            XNonce::from_slice(&entry.nonce),
            entry.ciphertext.as_slice(),
        )
        .map_err(|_| "Could not decrypt the vault entry".to_string())?;
    serde_json::from_slice(&plaintext).map_err(|_| "Invalid vault payload".into())
}

/// The key in `vault.key`. A new one is made only for an `empty` vault: with entries, a new key
/// could not open them and would lie where the right one belongs. A key file is never written over
/// or deleted, a damaged one is put aside under another name.
fn key_file(data_dir: &Path, empty: bool) -> Result<[u8; 32], String> {
    let path = data_dir.join("vault.key");
    let shown = path.display();
    match std::fs::read(&path) {
        Ok(bytes) => match parse_key(String::from_utf8_lossy(&bytes).trim()) {
            Ok(key) => return Ok(key),
            Err(why) if !empty => return Err(format!("{shown} is damaged, it {why}.")),
            Err(_) => {
                let aside = data_dir.join(format!("vault.key.damaged-{}", crate::short_id()));
                std::fs::rename(&path, &aside)
                    .map_err(|error| format!("Could not put {shown} aside: {error}"))?;
                warn!("vault", "Damaged key file put aside: {}", aside.display());
            }
        },
        // Also a link whose target is not there right now: that key may come back.
        Err(error)
            if error.kind() != std::io::ErrorKind::NotFound
                || std::fs::symlink_metadata(&path).is_ok() =>
        {
            return Err(format!("Could not read {shown}: {error}"));
        }
        Err(_) if !empty => return Err(format!("{shown} is missing.")),
        Err(_) => {}
    }
    let key = crate::random_bytes(32);
    write_key(data_dir, &path, &format!("{}\n", crate::hex(&key)))
        .map_err(|error| format!("Could not write {shown}: {error}"))?;
    Ok(key.try_into().expect("32 random bytes"))
}

/// Whole on the disk before it gets its name: a full disk or a crash leaves no half key.
fn write_key(data_dir: &Path, path: &Path, text: &str) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let temp = data_dir.join(format!("vault.key.{}.tmp", crate::short_id()));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&temp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written?;
    std::fs::File::open(data_dir)?.sync_all()
}

fn parse_key(text: &str) -> Result<[u8; 32], String> {
    let bytes = if text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        decode_hex(text)?
    } else {
        crate::text::base64_decode(text)
            .ok_or_else(|| "must be 32 bytes as hex or base64".to_string())?
    };
    bytes
        .try_into()
        .map_err(|_| "must contain exactly 32 bytes".to_string())
}

fn decode_hex(text: &str) -> Result<Vec<u8>, String> {
    (0..text.len())
        .step_by(2)
        .map(|index| {
            u8::from_str_radix(&text[index..index + 2], 16)
                .map_err(|_| "Invalid hex vault key".to_string())
        })
        .collect()
}

fn decode_base32(text: &str) -> Result<Vec<u8>, String> {
    let mut output = Vec::new();
    let mut buffer = 0u32;
    let mut bits = 0;
    for byte in text
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace() && *byte != b'=')
    {
        let value = match byte.to_ascii_uppercase() {
            b'A'..=b'Z' => byte.to_ascii_uppercase() - b'A',
            b'2'..=b'7' => byte - b'2' + 26,
            _ => return Err("Invalid base32 TOTP seed".into()),
        } as u32;
        buffer = (buffer << 5) | value;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            output.push((buffer >> bits) as u8);
        }
    }
    if output.is_empty() {
        Err("Invalid base32 TOTP seed".into())
    } else {
        Ok(output)
    }
}

/// Where `text` prints a card's security code. Three digits alone say nothing (a price, a room),
/// so only next to a card: behind its label, or behind a card number and its expiry date.
fn card_codes(text: &str) -> Vec<(usize, usize)> {
    const LABELS: [&str; 8] = [
        "cvc",
        "cvv",
        "cv2",
        "csc",
        "prüfziffer",
        "prüfnummer",
        "sicherheitscode",
        "security code",
    ];
    // Words that may stand between the label and the code.
    const BETWEEN: [&str; 7] = ["ist", "is", "lautet", "code", "nummer", "number", "value"];
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    // The digit group at `from`, and its end.
    let digits = |from: usize| {
        let len = bytes[from..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        (len, from + len)
    };
    let mut out = Vec::new();
    let mut code_at = |from: usize| {
        let (len, end) = digits(from);
        let goes_on = bytes.get(end).is_some_and(|b| b.is_ascii_alphanumeric());
        if (3..=4).contains(&len) && !goes_on {
            out.push((from, end));
        }
    };
    for label in LABELS {
        for (start, _) in lower.match_indices(label) {
            let mut at = start + label.len();
            if label.len() == 3 && bytes.get(at) == Some(&b'2') {
                at += 1;
            }
            let limit = at + 20;
            while at < bytes.len() && at <= limit && !bytes[at].is_ascii_digit() {
                if bytes[at].is_ascii_alphabetic() {
                    let word = bytes[at..]
                        .iter()
                        .take_while(|b| b.is_ascii_alphabetic())
                        .count();
                    if !BETWEEN.contains(&&lower[at..at + word]) {
                        break;
                    }
                    at += word;
                } else if bytes[at].is_ascii() {
                    at += 1;
                } else {
                    break;
                }
            }
            if bytes.get(at).is_some_and(u8::is_ascii_digit) && at <= limit + 8 {
                code_at(at);
            }
        }
    }
    // "4242 4242 4242 4242 12/30 123": the digit groups of each line, with where they stand.
    let mut groups: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at].is_ascii_digit() {
            let (_, end) = digits(at);
            groups.push((at, end));
            at = end;
        } else {
            at += 1;
        }
    }
    let joined = |a: (usize, usize), b: (usize, usize), by: &str| {
        bytes[a.1..b.0].iter().all(|c| by.as_bytes().contains(c)) && b.0 - a.1 <= 3
    };
    for i in 0..groups.len() {
        let len = |g: (usize, usize)| g.1 - g.0;
        // The number, in one piece or in blocks.
        let mut last = i;
        let mut count = len(groups[i]);
        while count < 19 && last + 1 < groups.len() && joined(groups[last], groups[last + 1], " -")
        {
            last += 1;
            count += len(groups[last]);
        }
        let [Some(&month), Some(&year), Some(&code)] =
            [1, 2, 3].map(|step| groups.get(last + step))
        else {
            continue;
        };
        if (13..=19).contains(&count)
            && len(month) == 2
            && matches!(len(year), 2 | 4)
            && joined(groups[last], month, " ,;|\t")
            && joined(month, year, " /|,;-")
            && joined(year, code, " ,;|\t")
        {
            code_at(code.0);
        }
    }
    out
}

/// The values of one vault entry that must never appear in text. Every value of a login, key, card
/// or note. An address and its contact data are visible (ADR 31 D4): the Orbi types them into the shop.
fn collect_entry_values(kind: &str, value: &Value, output: &mut Vec<String>) {
    if kind == "address" {
        return;
    }
    // A card's holder is a name, like an address's: it shows in the order card ("Lieferung an …").
    if kind == "payment_card" {
        if let Value::Object(fields) = value {
            for (key, field) in fields {
                // Not the security code: 3 or 4 digits would blank out prices and years everywhere. It is
                // never put into a text in the first place (ADR 31).
                if key != "holder" && key != "cvc" {
                    collect_values(field, output);
                }
            }
        }
        return;
    }
    collect_values(value, output);
}

/// Keys whose text is never a secret: the website, the account name, labels. Masking them
/// would blank the user's own words ("Melde dich auf http://localhost:4271 an") and the
/// Orbi's input. Password, code, key, token, card number and CVC are not in this list.
fn is_plain_key(key: &str) -> bool {
    matches!(
        key.to_lowercase().as_str(),
        "url"
            | "sites"
            | "site"
            | "website"
            | "host"
            | "domain"
            | "username"
            | "user"
            | "email"
            | "e-mail"
            | "label"
            | "name"
            | "title"
            | "holder"
    )
}

fn collect_values(value: &Value, output: &mut Vec<String>) {
    match value {
        // Without the space an older version saved around it: a program prints the value without.
        Value::String(value) if !value.trim().is_empty() => output.push(value.trim().to_string()),
        Value::Array(values) => values
            .iter()
            .for_each(|value| collect_values(value, output)),
        Value::Object(values) => {
            values
                .iter()
                .for_each(|(key, value)| match key.to_lowercase().as_str() {
                    // Plain, but an address can carry `user:pw@` or `?token=`: only those parts.
                    "url" | "site" | "sites" | "website" => {
                        if let Value::String(text) = value {
                            site_secrets(text, output);
                        }
                    }
                    _ if is_plain_key(key) => {}
                    _ => collect_values(value, output),
                })
        }
        _ => {}
    }
}

// ---------------------------------------------------------------- program API keys
// A program (Claude Code, Codex, …) signs in with an account OR with an API key the user pastes in
// the settings. The key lives in the vault under a reserved name and is handed to the program
// as the environment variable its command line tool reads.

/// (program, who issues the key, environment variables the program reads).
pub const PROGRAM_KEYS: [(&str, &str, &[&str]); 4] = [
    ("claude", "Anthropic", &["ANTHROPIC_API_KEY"]),
    ("codex", "OpenAI", &["OPENAI_API_KEY", "CODEX_API_KEY"]),
    ("antigravity", "Google", &["GEMINI_API_KEY"]),
    ("cursor", "Cursor", &["CURSOR_API_KEY"]),
];
const KEY_PREFIX: &str = "programm-schluessel-";

/// Step 7 names that only the server uses (P0-7): the 1Password token, the DHL key, the Composio
/// webhook secret, every `pay_*` secret of the pay container and the loopback test shop. An
/// Orbi can never run, read or log in with them. Compared without case.
pub const RESERVED_SERVER_SECRETS: &[&str] =
    &["onepassword", "dhl", "composio_webhook", "shop_test"];

/// Prefix of the pay container secrets (`pay_<shop>`).
pub const RESERVED_SERVER_PREFIX: &str = "pay_";

pub fn is_step7_reserved(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    RESERVED_SERVER_SECRETS.contains(&name.as_str()) || name.starts_with(RESERVED_SERVER_PREFIX)
}

/// Reserved vault names: hidden from the vault list and from Orbis, never usable by `secret_run`.
pub fn is_program_key(name: &str) -> bool {
    name.get(..KEY_PREFIX.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(KEY_PREFIX))
}

/// Orbis and the secret routes must never read or write a program's own key by name.
/// The text `store` answers when another entry already has the name; the routes turn it into
/// the `name_taken` code, so the app can point at the name field without reading English.
/// Why nothing of the vault can be used; the app shows its own sentence for it (core/ui.js).
const UNREADABLE: &str = "The vault cannot be read: its key is missing or does not fit. Put vault.key back from the backup and restart OrbitBot.";

pub const NAME_TAKEN: &str = "A secret with this name already exists";

/// The fields a secure form cannot do without (the app's VAULT_REQUIRED in core/secret-fields.js). The country of an
/// address is not among them: without one it is Germany.
fn required_fields(kind: &str) -> &'static [&'static str] {
    match kind {
        "login" => &["username", "password"],
        "api_key" | "note" => &["value"],
        "payment_card" => &["number", "holder", "expiry"],
        "address" => &["name", "street", "zip", "city"],
        _ => &[],
    }
}

/// The HTTP error for a failed vault save: a taken name is `409 name_taken`, the rest `400`.
pub fn save_error(error: String) -> crate::error::ApiError {
    if error == URL_INVALID {
        crate::error::ApiError::bad("vault_url_invalid", error)
    } else if error == TOTP_INVALID {
        crate::error::ApiError::bad("vault_totp_invalid", error)
    } else if error == NAME_TAKEN {
        crate::error::ApiError::conflict("name_taken", error)
    } else {
        crate::error::ApiError::new(axum::http::StatusCode::BAD_REQUEST, error)
    }
}

const URL_INVALID: &str = "The website address is not valid";
const TOTP_INVALID: &str = "The authenticator key is not valid";

/// A new website or authenticator key of a login has to be one a later sign-in can use.
fn check_login_value(field: &str, text: &str) -> Result<(), String> {
    match field {
        "url" => {
            let usable = !text.trim().contains(char::is_whitespace)
                && parse_site(text).is_some_and(|(url, bare)| {
                    // "nas" alone is a word; "http://nas" says it is an address.
                    matches!(url.scheme(), "http" | "https")
                        && url.host_str().is_some_and(|host| {
                            !bare
                                || host.contains('.')
                                || host == "localhost"
                                || host.starts_with('[')
                        })
                });
            usable.then_some(()).ok_or_else(|| URL_INVALID.into())
        }
        "totp" => decode_base32(text)
            .map(drop)
            .map_err(|_| TOTP_INVALID.into()),
        _ => Ok(()),
    }
}

fn reject_reserved(name: &str) -> Result<(), String> {
    if is_program_key(name.trim()) {
        return Err(
            "Dieser Name ist für Programm-Schlüssel reserviert und nicht für Befehle oder Geheimnisse gedacht"
                .into(),
        );
    }
    Ok(())
}

fn program_entry(program: &str) -> String {
    format!("{KEY_PREFIX}{program}")
}

fn key_spec(
    program: &str,
) -> Result<&'static (&'static str, &'static str, &'static [&'static str]), String> {
    PROGRAM_KEYS
        .iter()
        .find(|(id, ..)| *id == program)
        .ok_or_else(|| "Dieses Programm nimmt keinen Schlüssel an.".to_string())
}

/// "sk-ant-api03-abcdefgh…wxyz" -> "sk-a••••wxyz". Short keys show nothing of themselves.
pub fn mask_key(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() < 16 {
        return "••••••••".into();
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}••••{tail}")
}

/// Accepts a pasted `NAME="value"` line and checks that the rest looks like a key.
pub fn clean_key(raw: &str) -> Result<String, String> {
    let key = raw.trim();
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
    if key.len() < 8
        || key.len() > 4096
        || key.chars().any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err(
            "Das sieht nicht wie ein Schlüssel aus. Kopiere ihn noch einmal komplett.".into(),
        );
    }
    Ok(key.to_string())
}

/// A token of a Claude account (`claude setup-token`), not an API key. Only an older version stored one.
fn is_account_token(program: &str, key: &str) -> bool {
    program == "claude" && key.starts_with("sk-ant-oat")
}

impl crate::runner::App {
    fn program_key(&self, program: &str) -> Option<String> {
        self.vault
            .value_by_name(&self.db, &program_entry(program), "value")
            .ok()
    }

    /// This program runs with a key of the user, not with a sign-in.
    pub fn has_own_key(&self, program: &str) -> bool {
        self.program_key(program)
            .is_some_and(|key| !is_account_token(program, &key))
    }

    /// Environment for a run of this program: its own key, else for Claude Code its login folder.
    pub fn program_env(&self, program: &str) -> Vec<(String, String)> {
        if self.pc.has_own_programs() {
            return self.mac_program_env(program);
        }
        let key = self.program_key_env(program);
        match (program, self.claude_login()) {
            ("claude", Some(login)) if key.is_empty() => self.pc.claude_login_env(&login),
            _ => key,
        }
    }

    /// Its own key under the names it reads, nothing else.
    pub fn program_key_env(&self, program: &str) -> Vec<(String, String)> {
        let (Some(key), Ok((.., names))) = (self.program_key(program), key_spec(program)) else {
            return Vec::new();
        };
        // An older version stored a token of the Claude account (ADR 37). It works until the user
        // signs in again or out.
        if is_account_token(program, &key) {
            return vec![("CLAUDE_CODE_OAUTH_TOKEN".into(), key)];
        }
        names
            .iter()
            .map(|name| ((*name).to_string(), key.clone()))
            .collect()
    }

    /// Adds `keySet`, `keyMasked`, `keyLabel` and `via` ("key") to `GET /api/harnesses/auth`.
    /// A program with a key counts as signed in, unless its last run was rejected: then it
    /// stays `login` with `keyInvalid: true` and `reasonText` "Schlüssel abgelehnt". A Claude account
    /// token of an older version is no key: `via` is "token", and the user signs in again.
    pub fn add_key_state(&self, auth: &mut Value) {
        let Some(list) = auth["harnesses"].as_array_mut() else {
            return;
        };
        for (program, ..) in PROGRAM_KEYS {
            if !list.iter().any(|entry| entry["id"] == program) {
                list.push(json!({"id":program, "state":"missing", "canLogin":false}));
            }
        }
        let failed = self.failed_logins();
        for entry in list.iter_mut() {
            let id = entry["id"].as_str().unwrap_or("").to_string();
            let Ok((_, label, _)) = key_spec(&id) else {
                continue;
            };
            let mut key = self.program_key(&id);
            entry["keyLabel"] = json!(label);
            if key.take_if(|key| is_account_token(&id, key)).is_some()
                && entry["state"] != "missing"
            {
                let expired = failed.contains_key(&id);
                entry["state"] = json!(if expired { "login" } else { "ok" });
                entry["reason"] = json!(expired.then_some("expired"));
                entry["via"] = json!("token");
                if !entry["account"].is_object() {
                    entry["account"] = json!({});
                }
                entry["account"]["method"] = json!("token");
            }
            entry["keySet"] = json!(key.is_some());
            if let Some(key) = key {
                entry["keyMasked"] = json!(mask_key(&key));
                // The key runs the program, not the held-back sign-in (auth.rs `google_verify`).
                if let Some(fields) = entry.as_object_mut() {
                    fields.remove("verifyUrl");
                    if fields
                        .get("reason")
                        .is_some_and(|reason| reason == "verify" || reason == "no_answer")
                    {
                        fields.remove("reason");
                    }
                }
                // The key runs as whoever issued it: the stored login says nothing about it.
                if let Some(fields) = entry.as_object_mut() {
                    fields.remove("account");
                }
                if failed.contains_key(&id) && entry["state"] != "missing" {
                    // `harness_auth` already says `login` / `expired`; keep it and name the key.
                    entry["state"] = json!("login");
                    entry["keyInvalid"] = json!(true);
                    entry["reasonText"] = json!("Schlüssel abgelehnt");
                } else if entry["state"] != "missing" {
                    entry["state"] = json!("ok");
                    entry["via"] = json!("key");
                }
            }
        }
    }

    pub fn set_program_key(&self, program: &str, raw: &str) -> Result<Value, String> {
        key_spec(program)?;
        let key = clean_key(raw)?;
        if is_account_token(program, &key) {
            return Err(
                "Das gehört zu einem Claude-Konto und ist kein API-Schlüssel. Wähl „Konto“, um dich damit anzumelden.".into(),
            );
        }
        let name = program_entry(program);
        let existing = self.db.vault_entry_by_name(&name).map(|entry| entry.id);
        self.vault.store(
            &self.db,
            existing.as_deref(),
            &name,
            "api_key",
            &json!({"value":key}),
        )?;
        self.clear_auth_failed(program);
        if self.pc.has_own_programs() {
            self.mac_key_changed(program);
        }
        Ok(json!({"id":program, "keySet":true, "keyMasked":mask_key(&key)}))
    }

    /// Deletes the Claude account token of an older version; an API key stays.
    pub(crate) fn delete_claude_token(&self) -> Result<(), String> {
        match self.program_key("claude") {
            Some(key) if is_account_token("claude", &key) => {
                self.delete_program_key("claude").map(drop)
            }
            _ => Ok(()),
        }
    }

    pub fn delete_program_key(&self, program: &str) -> Result<Value, String> {
        key_spec(program)?;
        if let Some(entry) = self.db.vault_entry_by_name(&program_entry(program)) {
            self.vault.delete(&self.db, &entry.id)?;
            // The program runs on its login again, and a mark was about the key.
            self.clear_auth_failed(program);
            if crate::refresh::renews(program) {
                // A login that was refused meanwhile was not reported (`login_renewal_said`): the
                // next renewal asks again.
                self.db
                    .set_meta(&format!("auth_renew_dead:{program}"), "")
                    .report("forget a refused login");
            }
        }
        self.forget_reviewer_model();
        if self.pc.has_own_programs() {
            self.mac_key_changed(program);
        }
        Ok(json!({"id":program, "keySet":false}))
    }
}

fn valid_env(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        && !matches!(name, "PATH" | "HOME" | "AUTH_PASSWORD")
        && !name.starts_with("LD_")
        && !name.starts_with("ORBITBOT_")
        // Read by the docker CLI or the loader on the host: a secret never goes there (P0-3).
        && !crate::sandbox::host_reads_env(name)
}

/// The card scheme from the first digits (BIN) as the app's logo key (`core/brand-logos.js`
/// `cardBrand` reads the same ranges), or `None`.
pub fn card_scheme(digits: &str) -> Option<&'static str> {
    let first = |n: usize| -> u32 { digits.get(..n).and_then(|p| p.parse().ok()).unwrap_or(0) };
    if !digits.chars().all(|c| c.is_ascii_digit()) || digits.len() < 2 {
        return None;
    }
    match (first(2), first(3), first(4)) {
        _ if digits.starts_with('4') => Some("visa"),
        (34 | 37, _, _) => Some("americanexpress"),
        (51..=55, _, _) | (_, _, 2221..=2720) => Some("mastercard"),
        (_, _, 6011) | (_, 644..=649, _) | (65, _, _) => Some("discover"),
        (_, _, 3528..=3589) => Some("jcb"),
        (36 | 38 | 39, _, _) | (_, 300..=305, _) => Some("dinersclub"),
        _ => None,
    }
}

// Test-only helpers stay at the end, after the first `#[cfg(test)]`: tests/web/unit/server-text.test.js reads the user-facing
// error lines above it.
#[cfg(test)]
impl Vault {
    /// Reproduce an encrypted record from a version that retained security codes.
    pub(crate) fn save_card_with_old_cvc(
        &self,
        db: &Db,
        name: &str,
        update: &Value,
    ) -> Result<VaultEntry, String> {
        let mut entry = self.save(db, None, name, "payment_card", update)?;
        (entry.ciphertext, entry.nonce) = self.encrypt(update)?;
        db.put_vault_entry(&entry)?;
        Ok(entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_security_code_is_covered_only_next_to_a_card() {
        for (text, shown) in [
            ("CVC: 123", "CVC: ••••••"),
            ("cvv2 = 9876", "cvv2 = ••••••"),
            (r#"{"cvc":"123"}"#, r#"{"cvc":"••••••"}"#),
            (
                r#"<input name="cvc" value="123">"#,
                r#"<input name="cvc" value="••••••">"#,
            ),
            ("Die Prüfziffer ist 321.", "Die Prüfziffer ist ••••••."),
            (
                "4242 4242 4242 4242, 12/30, 123",
                "4242 4242 4242 4242, 12/30, ••••••",
            ),
            // Ordinary numbers stay.
            ("Das kostet 123 € seit 2026.", ""),
            ("Raum 123, Beginn 14:30", ""),
            ("Fragen zum CVC? Ruf 0800 an.", ""),
            ("Die Karte 4242 4242 4242 4242: 100 € Limit", ""),
        ] {
            let shown = if shown.is_empty() { text } else { shown };
            let mut covered = text.to_string();
            for (start, end) in card_codes(text).into_iter().rev() {
                covered.replace_range(start..end, "••••••");
            }
            assert_eq!(covered, shown, "{text}");
        }
    }

    /// Directly on a Mac nobody can take over the Orbi's browser: no answer may promise it.
    #[test]
    fn a_captcha_hands_over_the_screen_only_where_there_is_one() {
        for filled in [true, false] {
            let text = |screen| {
                let answer = login_answer(&End::NeedsUser { filled }, "Shop", screen);
                assert_eq!(answer["status"], "needs_user");
                answer["message"].as_str().unwrap().to_string()
            };
            assert!(text(true).contains("Übergib den Bildschirm"));
            let without = text(false);
            assert!(!without.contains("Bildschirm"), "{without}");
            assert!(!without.contains("klick auf Anmelden"), "{without}");
            assert!(without.contains("im eigenen Browser"), "{without}");
        }
    }

    #[test]
    fn overlapping_secrets_are_masked_together() {
        // Regression: masking one value first broke the other's match and left its tail readable.
        let vault = Vault {
            data_dir: PathBuf::new(),
            configured: String::new(),
            key: RwLock::new(Some([0; 32])),
            values: RwLock::new(vec!["abcdef".into()]),
            temp: RwLock::new(Vec::new()),
        };
        let now = Instant::now();
        // A vault value and a 1Password value that overlap without one holding the other.
        vault.add_temp_mask_at("defghi", now);
        assert_eq!(vault.mask_at("abcdefghi", now), "••••••");
        assert_eq!(vault.mask_at("defghi abcdef", now), "•••••• ••••••");
        vault.add_temp_mask_at("abcdefgh", now);
        vault.add_temp_mask_at("ghij1234", now);
        assert_eq!(vault.mask_at("x abcdefghij1234 y", now), "x •••••• y");
        assert_eq!(vault.mask_at("ghij1234 abcdefgh", now), "•••••• ••••••");
        // Overlapping hits of one value: "aaaa" inside "aaaaa" leaves no 'a'.
        vault.add_temp_mask_at("aaaa", now);
        assert_eq!(vault.mask_at("<aaaaa>", now), "<••••••>");
        assert_eq!(vault.mask_at("ä abcdefgh ö", now), "ä •••••• ö");
        // A value past its deadline no longer counts, the vault value still does.
        let later = now + TEMP_MASK_TTL + Duration::from_secs(1);
        assert_eq!(vault.mask_at("abcdefghi", later), "••••••ghi");
    }

    #[test]
    fn a_1password_value_that_holds_a_vault_value_is_masked_whole() {
        let app = crate::runner::test_app();
        app.vault
            .save(&app.db, None, "Kurz", "api_key", &json!({"value": "abcd"}))
            .unwrap();
        // A 1Password password that contains the shorter vault value: masking the vault value
        // first must not leave the rest of the password readable.
        app.vault.add_temp_mask("xyzw-abcd-9876");
        let masked = app.vault.mask("Passwort: xyzw-abcd-9876 Ende");
        assert_eq!(masked, "Passwort: •••••• Ende");
        // And the other way: a vault value that contains a shorter 1Password value.
        app.vault
            .save(
                &app.db,
                None,
                "Lang",
                "api_key",
                &json!({"value": "qq-tmpv-long-secret"}),
            )
            .unwrap();
        app.vault.add_temp_mask("tmpv");
        assert_eq!(app.vault.mask("Key qq-tmpv-long-secret."), "Key ••••••.");
    }

    #[test]
    fn a_secret_never_goes_into_a_variable_the_host_reads() {
        assert!(valid_env("MAIL_PASSWORD"));
        for name in [
            "PATH",
            "DOCKER_HOST",
            "LD_PRELOAD",
            "DYLD_INSERT_LIBRARIES",
            "https_proxy",
        ] {
            assert!(!valid_env(name), "{name}");
        }
    }

    #[test]
    fn secret_command_output_is_capped() {
        // Regression (rust-core M6): a streaming command cannot fill the daemon's memory.
        let mut command = std::process::Command::new("sh");
        command.args(["-c", "yes | head -c 50000000"]);
        let (status, text) = run_capped(&mut command, 1000, Duration::from_secs(60)).unwrap();
        assert!(status.success());
        assert!(text.len() < 1100, "{}", text.len());
        assert!(text.ends_with("[Ausgabe gekürzt]"));
    }

    #[test]
    fn secret_command_is_stopped_after_the_time_limit() {
        // Regression (rust-core M6): the whole process group dies, not only `sh`.
        let mut command = std::process::Command::new("sh");
        command.args(["-c", "sleep 999 & sleep 999"]);
        let started = Instant::now();
        let error = run_capped(&mut command, 1000, Duration::from_millis(300)).unwrap_err();
        assert!(error.contains("gestoppt"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_background_child_cannot_hold_the_secret_run_open() {
        // Review rust F5: `sh` exits at once, `sleep` keeps the pipes open.
        let mut command = std::process::Command::new("sh");
        command.args(["-c", "sleep 100000 &"]);
        let started = Instant::now();
        let (status, _) = run_capped(&mut command, 1000, Duration::from_secs(60)).unwrap();
        assert!(status.success());
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_child_outside_the_group_cannot_hold_the_secret_run_open() {
        // Follow-up F5: `setsid` leaves the process group, so the group kill misses it.
        let mut command = std::process::Command::new("sh");
        // Perl's POSIX::setsid instead of the setsid tool, which macOS does not ship.
        command.args([
            "-c",
            // The parent waits for the pipe to close on exec, so `sh` cannot end before setsid ran.
            "perl -MPOSIX -e 'pipe R, W; if (fork) { close W; <R>; exit } POSIX::setsid(); exec @ARGV' sleep 30 >&2",
        ]);
        let started = Instant::now();
        let (status, text) = run_capped(&mut command, 1000, Duration::from_secs(4)).unwrap();
        assert!(status.success());
        assert!(text.contains("unvollständig"), "{text}");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn program_keys_are_masked_cleaned_and_named_per_program() {
        assert_eq!(mask_key("sk-ant-api03-abcdefghij-WXYZ"), "sk-a••••WXYZ");
        assert_eq!(mask_key("short"), "••••••••");
        assert_eq!(
            clean_key("  ANTHROPIC_API_KEY=\"sk-ant-1234567890\" ").unwrap(),
            "sk-ant-1234567890"
        );
        assert!(clean_key("two words here").is_err());
        assert!(clean_key("abc").is_err());
        assert!(is_program_key(&program_entry("claude")) && !is_program_key("composio"));
        let names = |program| key_spec(program).unwrap().2;
        assert_eq!(names("claude"), ["ANTHROPIC_API_KEY"]);
        assert_eq!(names("codex"), ["OPENAI_API_KEY", "CODEX_API_KEY"]);
        assert_eq!(names("antigravity"), ["GEMINI_API_KEY"]);
        assert_eq!(names("cursor"), ["CURSOR_API_KEY"]);
        assert!(key_spec("fake").is_err());
    }

    #[test]
    fn login_only_fills_saved_or_allowed_websites() {
        let saved = "https://example.com/login";
        let allowed = |sites: &str, url: &str| {
            matches!(
                login_url(saved, sites, Some(url)).unwrap(),
                LoginSite::Allowed(_)
            )
        };
        assert!(matches!(
            login_url(saved, "", None).unwrap(),
            LoginSite::Allowed(url) if url == saved
        ));
        assert!(allowed("", "https://example.com/other"));
        assert!(!allowed("", "https://evil.test/login"));
        assert!(!allowed("", "https://example.com.evil.test/"));
        assert!(!allowed("", "http://example.com/login"));
        assert!(allowed(
            "shop.test, https://login.example.org",
            "https://shop.test/a"
        ));
        assert!(allowed(
            "shop.test\nhttps://login.example.org",
            "https://login.example.org/"
        ));
        assert!(login_url(saved, "", Some("file:///etc/passwd")).is_err());
    }

    /// Regression: "otto.de" is taken when it is saved, but no sign-in with it ever began.
    #[test]
    fn a_website_saved_without_https_can_be_signed_in_to() {
        let page = |saved: &str, url: Option<&str>| match login_url(saved, "", url).unwrap() {
            LoginSite::Allowed(url) => url,
            LoginSite::Foreign { site } => format!("foreign {site}"),
        };
        assert_eq!(page("example.com", None), "https://example.com/");
        for (saved, url, opened) in [
            (
                "example.com",
                "https://example.com/login",
                "https://example.com/login",
            ),
            (
                "example.com",
                "example.com/login",
                "https://example.com/login",
            ),
            (
                "localhost:4271",
                "https://localhost:4271/x",
                "https://localhost:4271/x",
            ),
            (
                "example.com",
                "http://example.com",
                "foreign http://example.com",
            ),
            (
                "example.com",
                "https://evil.test",
                "foreign https://evil.test",
            ),
        ] {
            assert_eq!(page(saved, Some(url)), opened, "{saved} {url}");
        }
        assert!(login_url("example.com", "", Some("file:///etc/passwd")).is_err());
        let app = crate::runner::test_app();
        let values = json!({"url": "example.com", "username": "anna", "password": "pw-123456"});
        app.vault
            .save(&app.db, None, "Beispiel", "login", &values)
            .unwrap();
        for url in [None, Some("https://example.com/login")] {
            assert_eq!(
                app.own_login_host("Beispiel", url).as_deref(),
                Some("example.com")
            );
        }
    }

    /// Asked whether the login is still right, people wrote the new password into the chat.
    #[test]
    fn a_refused_login_sends_the_user_to_the_vault_not_the_password_to_the_chat() {
        let answer = login_answer(&End::Refused, "Shop", true);
        assert_eq!(answer["status"], "failed");
        let text = answer["message"].as_str().unwrap();
        assert!(text.contains("„Tresor“"), "{text}");
        assert!(text.contains("nicht in den Chat"), "{text}");
    }

    #[test]
    fn a_space_around_a_copied_value_is_not_saved_and_never_uncovers_it() {
        let app = crate::runner::test_app();
        let saved = |name: &str, kind: &str, values: Value| {
            let entry = app.vault.save(&app.db, None, name, kind, &values).unwrap();
            (app.vault.values(&entry).unwrap(), entry)
        };
        let (login, _) = saved(
            "Shop",
            "login",
            json!({"username": "a@b.de ", "password": " pw 12345 "}),
        );
        assert_eq!(login["username"], "a@b.de");
        assert_eq!(login["password"], " pw 12345 ", "a password stays as typed");
        let (note, _) = saved("Notiz", "note", json!({"value": "  eingerückt\n"}));
        assert_eq!(note["value"], "  eingerückt\n");
        let (_, mut key) = saved("Dienst", "api_key", json!({"value": " sk-test-1234\n"}));
        assert_eq!(app.vault.env_value(&key).unwrap(), "sk-test-1234");
        // An entry of an older version still has the space; the program prints the key without it.
        (key.ciphertext, key.nonce) = app
            .vault
            .encrypt(&json!({"value": "sk-alt-5678 "}))
            .unwrap();
        app.db.put_vault_entry(&key).unwrap();
        app.vault.refresh_values(&app.db).unwrap();
        assert_eq!(app.vault.mask("key=sk-alt-5678\n"), "key=••••••\n");
    }

    #[test]
    fn a_logins_user_name_is_not_masked_but_password_and_code_are() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        let vault = Vault {
            data_dir: PathBuf::new(),
            configured: String::new(),
            key: RwLock::new(Some([7; 32])),
            values: RwLock::new(Vec::new()),
            temp: RwLock::new(Vec::new()),
        };
        vault
            .save(
                &db,
                None,
                "schule",
                "login",
                &json!({"username":"anna@schule.de", "password":"geheim-4711", "totp":"JBSWY3DP"}),
            )
            .unwrap();
        vault.refresh_values(&db).unwrap();
        assert_eq!(
            vault.mask("Angemeldet als anna@schule.de mit geheim-4711 und JBSWY3DP"),
            "Angemeldet als anna@schule.de mit •••••• und ••••••"
        );
    }

    #[test]
    fn login_cards_show_hosts_and_readable_names() {
        assert_eq!(host_of("http://127.0.0.1:4272/login?x=1"), "127.0.0.1");
        assert_eq!(
            host_of("https://www.moodle.schulportal.example"),
            "moodle.schulportal.example"
        );
        // The backslash ends the host like a slash: the real host is a.de, not b.de.
        assert_eq!(host_of(r"https://a.de\@b.de"), "a.de");
        assert_eq!(host_of("https://user:pw@www.c.de:8443/x?y#z"), "c.de");
        assert_eq!(
            host_of("moodle.schulportal.example/login"),
            "moodle.schulportal.example"
        );
        assert_eq!(
            readable_login_name("localhost4271", Some("http://localhost:4271")),
            "localhost"
        );
        assert_eq!(
            readable_login_name(
                "moodle",
                Some("https://lernplattform.moodle.schulportal.example")
            ),
            "moodle"
        );
        assert_eq!(
            readable_login_name(
                "www.moodle.schulportal.example",
                Some("https://auth.schulportal.example:8443")
            ),
            "auth.schulportal.example"
        );
        assert_eq!(readable_login_name("moodle", None), "moodle");
        assert_eq!(readable_login_name("localhost4271", None), "localhost4271");
    }

    #[test]
    fn a_logins_website_and_labels_are_never_masked() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        let vault = Vault {
            data_dir: PathBuf::new(),
            configured: String::new(),
            key: RwLock::new(Some([7; 32])),
            values: RwLock::new(Vec::new()),
            temp: RwLock::new(Vec::new()),
        };
        vault
            .save(
                &db,
                None,
                "localhost4271",
                "login",
                &json!({"url":"http://localhost:4271", "site":"localhost", "email":"max@beispiel.de",
                        "label":"Testseite", "password":"geheim-4711"}),
            )
            .unwrap();
        vault.refresh_values(&db).unwrap();
        let text =
            "Melde dich bitte auf http://localhost:4271 an (localhost, Testseite, max@beispiel.de)";
        assert_eq!(vault.mask(text), text);
        assert_eq!(vault.mask("pw geheim-4711"), "pw ••••••");
    }

    #[test]
    fn a_website_keeps_its_address_but_not_its_password_or_query_values() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        let vault = Vault {
            data_dir: PathBuf::new(),
            configured: String::new(),
            key: RwLock::new(Some([7; 32])),
            values: RwLock::new(Vec::new()),
            temp: RwLock::new(Vec::new()),
        };
        // Saved from the settings: user info, query and fragment are cut off server side.
        let entry = vault
            .save(
                &db,
                None,
                "schule",
                "login",
                &json!({"url":"https://u:hunter22@schule.example/login?token=abcd1234#frag-9876",
                        "sites":"a.example?k=zzzz1111, https://b.example", "password":"geheim-4711"}),
            )
            .unwrap();
        let values = vault.values(&entry).unwrap();
        assert_eq!(values["url"], "https://schule.example/login");
        assert_eq!(values["sites"], "a.example, https://b.example");
        // An address that is kept as typed (`site`) is masked only where it holds a secret.
        vault
            .save(
                &db,
                None,
                "andere",
                "login",
                &json!({"site":"https://u:hunter22@schule.example/x?token=abcd1234#frag-9876",
                        "password":"geheim-0815"}),
            )
            .unwrap();
        vault.refresh_values(&db).unwrap();
        assert_eq!(
            vault.mask("auf https://u:hunter22@schule.example/x?token=abcd1234#frag-9876"),
            "auf https://u:••••••@schule.example/x?token=••••••#••••••"
        );
        assert_eq!(
            vault.mask("auf https://schule.example/login"),
            "auf https://schule.example/login"
        );
    }

    #[test]
    fn stored_password_is_masked_everywhere_it_can_be_returned() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        let vault = Vault {
            data_dir: PathBuf::new(),
            configured: String::new(),
            key: RwLock::new(Some([7; 32])),
            values: RwLock::new(Vec::new()),
            temp: RwLock::new(Vec::new()),
        };
        let entry = vault
            .save(
                &db,
                None,
                "mail",
                "login",
                &json!({"username":"user", "password":"not-in-output"}),
            )
            .unwrap();
        let stored = db.vault_entry(&entry.id).unwrap();
        assert!(!String::from_utf8_lossy(&stored.ciphertext).contains("not-in-output"));
        assert!(
            !serde_json::to_string(&stored)
                .unwrap()
                .contains("not-in-output")
        );
        assert!(
            !serde_json::to_string(&db.vault_entries())
                .unwrap()
                .contains("not-in-output")
        );
        assert_eq!(
            vault.mask("output not-in-output and again not-in-output"),
            "output •••••• and again ••••••"
        );
        let shown = vault.mask_json(&json!({"message":"not-in-output"}));
        assert_eq!(shown["message"], "••••••");
    }

    fn key_entry(app: &crate::runner::App, program: &str, state: &str) -> Value {
        let mut auth = json!({"harnesses":[{"id":program, "state":state, "canLogin":true}]});
        app.add_key_state(&mut auth);
        auth["harnesses"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == program)
            .unwrap()
            .clone()
    }

    #[test]
    fn a_rejected_key_stays_failed_until_a_new_key_is_saved() {
        let app = crate::runner::test_app();
        app.set_program_key("claude", "sk-ant-first-key-1234")
            .unwrap();
        let entry = key_entry(&app, "claude", "ok");
        assert_eq!(entry["state"], "ok");
        assert_eq!(entry["via"], "key");
        assert!(entry["keyInvalid"].is_null());
        assert!(app.has_own_key("claude") && !app.has_own_key("codex"));

        // The program rejected the key: the same run marks the program as failed.
        app.mark_auth_failed("claude");
        let entry = key_entry(&app, "claude", "login");
        assert_eq!(entry["state"], "login");
        assert_eq!(entry["keyInvalid"], true);
        assert_eq!(entry["reasonText"], "Schlüssel abgelehnt");
        assert!(
            entry["via"].is_null(),
            "a rejected key is not a working sign-in"
        );
        assert_eq!(entry["keySet"], true);
        // A program that is not installed stays "missing", with or without failure.
        assert_eq!(key_entry(&app, "claude", "missing")["state"], "missing");

        // Saving a new key clears the failure.
        app.set_program_key("claude", "sk-ant-second-key-5678")
            .unwrap();
        let entry = key_entry(&app, "claude", "ok");
        assert_eq!(entry["state"], "ok");
        assert_eq!(entry["via"], "key");
        assert!(entry["keyInvalid"].is_null());

        // A rejected key that is deleted leaves no failure on the login behind it, for any program.
        for program in ["claude", "cursor"] {
            app.set_program_key(program, "sk-ant-third-key-9012")
                .unwrap();
            app.mark_auth_failed(program);
            app.delete_program_key(program).unwrap();
            assert!(!app.failed_logins().contains_key(program), "{program}");
        }
    }

    #[test]
    fn a_key_hides_the_stored_login_and_a_held_back_google_account() {
        let app = crate::runner::test_app();
        let held = json!({"harnesses":[{"id":"antigravity", "state":"login", "reason":"verify", "verifyUrl":"https://accounts.google.com/test", "canLogin":true, "account":{"email":"test@example.com"}}]});
        let mut auth = held.clone();
        app.add_key_state(&mut auth);
        assert_eq!(
            auth["harnesses"][0]["reason"], "verify",
            "no key: unchanged"
        );
        app.set_program_key("antigravity", "AIzaTEST-ONLY-1234567890")
            .unwrap();
        let mut auth = held;
        app.add_key_state(&mut auth);
        let entry = &auth["harnesses"][0];
        assert_eq!(entry["via"], "key");
        assert!(entry["reason"].is_null() && entry["verifyUrl"].is_null());
        assert!(
            entry["account"].is_null(),
            "the key runs as whoever issued it"
        );
    }

    #[test]
    fn tokens_of_a_claude_account_are_masked_by_their_form() {
        let app = crate::runner::test_app();
        let printed = r#"{"accessToken":"sk-ant-oat01-TEST_only-1","refreshToken":"sk-ant-ort01-TEST-ONLY-2"} ä"#;
        assert_eq!(
            app.vault.mask(printed),
            r#"{"accessToken":"••••••","refreshToken":"••••••"} ä"#
        );
        // Talking about them stays readable, and other keys count by their stored value as before.
        for plain in [
            "beginnt mit sk-ant-oat01",
            "sk-ant-oat…",
            "sk-ant-api03-TEST-ONLY-3",
        ] {
            assert_eq!(app.vault.mask(plain), plain);
        }
    }

    #[test]
    fn a_stored_claude_account_token_works_on_but_no_new_one_is_taken() {
        let app = crate::runner::test_app();
        let token = "sk-ant-oat01-TEST-ONLY-123456";
        // Nobody can store one any more; Claude Code keeps its login itself (ADR 37).
        let refused = app.set_program_key("claude", token).unwrap_err();
        assert!(refused.contains("Konto"), "{refused}");
        assert!(app.program_key_env("claude").is_empty());
        // One that an older version stored still runs, as an account and not as a key.
        let stored = |app: &crate::runner::App| {
            let values = json!({"value":token});
            app.vault
                .store(&app.db, None, &program_entry("claude"), "api_key", &values)
                .unwrap();
        };
        stored(&app);
        let env = vec![("CLAUDE_CODE_OAUTH_TOKEN".to_string(), token.to_string())];
        assert_eq!(app.program_env("claude"), env);
        let entry = key_entry(&app, "claude", "login");
        assert_eq!(
            (&entry["state"], &entry["via"], &entry["keySet"]),
            (&json!("ok"), &json!("token"), &json!(false))
        );
        assert_eq!(entry["account"], json!({"method":"token"}));
        assert!(!entry.to_string().contains("sk-ant"), "{entry}");
        assert_eq!(key_entry(&app, "claude", "missing")["state"], "missing");
        // A rejected one asks for a new sign-in, not for another key.
        app.mark_auth_failed("claude");
        let entry = key_entry(&app, "claude", "login");
        assert_eq!(entry["reason"], "expired");
        assert!(entry["keyInvalid"].is_null());
        // Sign-out and a new sign-in delete it; a real API key stays at a sign-out.
        app.delete_claude_token().unwrap();
        assert!(app.program_env("claude").is_empty());
        app.set_program_key("claude", "sk-ant-first-key-1234")
            .unwrap();
        app.delete_claude_token().unwrap();
        assert_eq!(app.program_key_env("claude").len(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_secure_form_wants_every_field_and_says_why_it_cannot_save() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "none", None, None, true);
        // Half a login neither closes the card nor saves anything.
        let form = app.secret_form(&bot.id, "Forum", "login").unwrap();
        let id = form["messageId"].as_i64().unwrap();
        let half = json!({"username": "anna", "password": " "});
        assert_eq!(
            app.fill_secure_form(id, &half).unwrap_err().code,
            "form_incomplete"
        );
        assert!(app.db.vault_entry_by_name("Forum").is_none());
        assert_eq!(
            app.db.message(id).unwrap().card.unwrap()["status"],
            "pending"
        );
        let whole = json!({"username": "anna", "password": "pw-123456"});
        // The name was taken in the meantime: the form has no name field, so it has its own code.
        let other = app
            .vault
            .save(&app.db, None, "Forum", "login", &whole)
            .unwrap();
        assert_eq!(
            app.fill_secure_form(id, &whole).unwrap_err().code,
            "form_name_taken"
        );
        app.db.delete_vault_entry(&other.id).unwrap();
        app.fill_secure_form(id, &whole).unwrap();
        assert_eq!(
            app.fill_secure_form(id, &whole).unwrap_err().code,
            "form_already_filled"
        );
    }

    #[test]
    fn reserved_program_key_names_are_refused_everywhere_but_set_program_key() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let name = program_entry("claude");
        let values = json!({"value":"sk-ant-secret-1234"});
        // Routes and forms (all go through `save`).
        assert!(
            app.vault
                .save(&app.db, None, &name, "api_key", &values)
                .is_err()
        );
        assert!(
            app.vault
                .save(&app.db, None, &format!(" {name}x "), "note", &values)
                .is_err()
        );
        let normal = app
            .vault
            .save(&app.db, None, "mein-schluessel", "api_key", &values)
            .unwrap();
        assert!(
            app.vault
                .save(&app.db, Some(&normal.id), &name, "api_key", &values)
                .is_err()
        );
        // The real program key works only through set_program_key, and cannot be edited.
        app.set_program_key("claude", "sk-ant-first-key-1234")
            .unwrap();
        let reserved = app.db.vault_entry_by_name(&name).unwrap();
        assert!(
            app.vault
                .save(&app.db, Some(&reserved.id), "umbenannt", "api_key", &values)
                .is_err()
        );
        assert!(
            app.vault
                .add_site(&app.db, &reserved.id, "https://example.com")
                .is_err()
        );
        // Orbi commands.
        let command = vec!["echo".to_string()];
        assert!(app.secret_run(&bot.id, &name, "KEY", &command).is_err());
        assert!(app.secret_totp(&name).is_err());
        assert!(app.browser_login(&bot.id, &name, None, None).is_err());
        let form = app.secret_form(&bot.id, &name, "api_key").unwrap();
        let id = form["messageId"].as_i64().unwrap();
        assert!(app.fill_secure_form(id, &values).is_err());
        // No form or entry appeared for an unused reserved name.
        assert!(
            app.db
                .vault_entry_by_name(&program_entry("codex"))
                .is_none()
        );
        assert!(
            app.secret_run(&bot.id, &program_entry("codex"), "KEY", &command)
                .is_err()
        );
        assert_eq!(
            app.vault.value_by_name(&app.db, &name, "value").unwrap(),
            "sk-ant-first-key-1234"
        );
    }

    #[test]
    fn orbis_never_use_the_servers_own_secrets() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let values =
            json!({"value":"geheim-1234", "totp":"JBSWY3DPEHPK3PXP", "url":"https://example.com"});
        for name in ["composio", "mcp-key", "frei"] {
            app.vault
                .save(&app.db, None, name, "api_key", &values)
                .unwrap();
        }
        app.add_mcp_server(&json!({
            "name":"extern", "kind":"https", "url":"https://mcp.example.com",
            "headers":[{"name":"Authorization", "secret":"mcp-key"}]
        }))
        .unwrap();
        let command = vec!["echo".to_string()];
        for name in ["composio", "Composio", " composio ", "mcp-key", "MCP-KEY"] {
            assert!(app.is_server_secret(name), "{name}");
            for error in [
                app.secret_run(&bot.id, name, "KEY", &command).err(),
                app.secret_totp(name).err(),
                app.browser_login(&bot.id, name, None, None).err(),
            ] {
                assert!(error.unwrap().contains("nur OrbitBot selbst"), "{name}");
            }
        }
        // The key the settings keep for an own MCP server stays closed after the server is removed.
        app.vault
            .save(&app.db, None, "MCP fern", "api_key", &values)
            .unwrap();
        let server = app
            .add_mcp_server(&json!({
                "name":"fern", "kind":"https", "url":"https://mcp.example.com",
                "headers":[{"name":"Authorization", "secret":"MCP fern"}]
            }))
            .unwrap();
        app.delete_mcp_server(&server.id).unwrap();
        for name in ["MCP fern", " mcp Fern "] {
            assert!(app.is_server_secret(name), "{name}");
            let error = app.secret_run(&bot.id, name, "KEY", &command).unwrap_err();
            assert!(error.contains("nur OrbitBot selbst"), "{name}");
        }
        for name in ["MCP", "mcpx", "mc–p"] {
            assert!(!app.is_server_secret(name), "{name}");
        }
        assert!(!app.is_server_secret("frei"));
        assert!(app.secret_run(&bot.id, "frei", "KEY", &command).is_ok());
        assert!(app.secret_totp("frei").is_ok());
        // A website password never goes to a command.
        app.vault
            .save(
                &app.db,
                None,
                "laden",
                "login",
                &json!({"username":"a@example.com", "password":"geheim-5678", "url":"https://example.com"}),
            )
            .unwrap();
        let error = app.secret_run(&bot.id, "laden", "KEY", &command);
        assert!(error.unwrap_err().contains("browser login"));
        // The vault ignores case when it looks a name up, so the reserved prefix does too.
        assert!(is_program_key("PROGRAMM-Schluessel-claude"));
    }

    #[test]
    fn reserved_step7_names_are_refused_everywhere() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let values = json!({"value":"geheim-1234", "totp":"JBSWY3DPEHPK3PXP"});
        let command = vec!["echo".to_string()];
        for name in [
            "onepassword",
            "OnePassword",
            "dhl",
            "DHL",
            " dhl ",
            "composio_webhook",
            "Composio_Webhook",
            "pay_dhl",
            "PAY_shop",
            "pay_",
            "shop_test",
            "SHOP_TEST",
        ] {
            // Even when such an entry exists, an Orbi cannot use it.
            let _ = app.vault.save(&app.db, None, name, "api_key", &values);
            assert!(app.is_server_secret(name), "{name}");
            for error in [
                app.secret_run(&bot.id, name, "KEY", &command).err(),
                app.secret_totp(name).err(),
                app.browser_login(&bot.id, name, None, None).err(),
            ] {
                assert!(error.expect(name).contains("nur OrbitBot selbst"), "{name}");
            }
        }
        for name in [
            "dhl-privat",
            "payment",
            "mein_pay_key",
            "onepassword2",
            "frei",
        ] {
            assert!(!app.is_server_secret(name), "{name}");
        }
    }

    #[test]
    fn a_redirect_to_another_site_never_gets_the_login() {
        let app = crate::runner::test_app();
        app.browser
            .store(true, std::sync::atomic::Ordering::Relaxed);
        app.vault
            .save(&app.db, None, "schule", "login",
                &json!({"url":"https://schule.example/login", "username":"benutzer-x9", "password":"pass-1234"}))
            .unwrap();
        // The page after `open`, then one page per look; the last one stays.
        let login = |pages: Vec<Value>, allowed_once: Option<&str>| {
            let script = crate::browser_form::tests::Script::new(pages);
            let entry = app.db.vault_entry_by_name("schule").unwrap();
            let sites = app.vault.values(&entry).unwrap()["sites"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            let result = app.fill_login(
                &script,
                &entry,
                ("benutzer-x9", "pass-1234"),
                (
                    "https://schule.example/login",
                    format!("{sites}\n{}", allowed_once.unwrap_or_default()),
                ),
                "https://schule.example/login",
            );
            let typed = script.log().join("\n");
            let site = match result {
                Ok(Login::Foreign { site, .. }) => site,
                Ok(Login::Done(answer)) => answer["status"].as_str().unwrap().to_string(),
                Ok(Login::OnePassword(_)) => "onepassword".into(),
                Err(error) => error,
            };
            (
                site,
                typed.contains("benutzer-x9"),
                typed.contains("pass-1234"),
            )
        };
        let user = |url: &str| json!({"url": url, "user": true, "submit": true});
        let pass = |url: &str| json!({"url": url, "password": true, "submit": true});
        let home = |url: &str| json!({"url": url, "signedIn": true});
        let (own, evil) = ("https://schule.example/x", "https://boese.example/login");
        let foreign = "https://boese.example".to_string();
        assert_eq!(
            login(vec![user(own), pass(own), home(own)], None),
            ("done".into(), true, true)
        );
        // The page moves on after the user name: that is no redirect of the navigation.
        assert_eq!(
            login(vec![user(own), pass(evil)], None),
            (foreign.clone(), true, false)
        );
        assert_eq!(
            login(vec![user(evil)], None),
            (foreign.clone(), false, false)
        );
        // The site the user allowed once is fine, any other one is not.
        assert_eq!(
            login(vec![user(own), pass(evil), home(evil)], Some(&foreign)),
            ("done".into(), true, true)
        );
        assert_eq!(
            login(
                vec![user(own), pass("https://dritte.example/")],
                Some(&foreign)
            ),
            ("https://dritte.example".into(), true, false)
        );
        // A redirect of the saved page's own navigation to a sign-on host is a card too, and
        // nothing is remembered until the user says so.
        let sso = "https://auth.schule.example/login";
        assert_eq!(
            login(vec![user(sso), pass(sso)], None),
            ("https://auth.schule.example".into(), false, false)
        );
        let entry = app.db.vault_entry_by_name("schule").unwrap();
        assert!(app.vault.values(&entry).unwrap()["sites"].is_null());
        // An address the Orbi names on the saved site that redirects elsewhere is foreign, and
        // the entry learns nothing from it: the saved site can have an open redirect.
        let open_redirect = "https://schule.example/out?to=https://boese.example";
        let script = crate::browser_form::tests::Script::new(vec![user(evil), pass(evil)]);
        let entry = app.db.vault_entry_by_name("schule").unwrap();
        let result = app.fill_login(
            &script,
            &entry,
            ("benutzer-x9", "pass-1234"),
            ("https://schule.example/login", String::new()),
            open_redirect,
        );
        assert!(
            matches!(result, Ok(Login::Foreign { ref site, .. }) if *site == foreign),
            "{result:?}"
        );
        assert!(!script.log().join("\n").contains("pass-1234"));
        assert!(app.vault.values(&entry).unwrap()["sites"].is_null());
        let plain = "http://boese.example/login";
        assert_eq!(
            login(vec![user(plain)], None),
            ("http://boese.example".into(), false, false)
        );
        // Not a web page: nothing is filled.
        assert_eq!(
            login(vec![user("about:blank")], None),
            ("Der Browser zeigt keine Webseite.".into(), false, false)
        );
    }

    /// A program that prints nothing and exits 0 did not fill anything; the values are never in
    /// an argument (P0-3).
    #[test]
    fn a_browser_that_says_nothing_is_no_login() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("orbitbot-login-{}", crate::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("agent-browser");
        std::fs::write(
            &bin,
            format!(
                "#!/bin/sh\necho \"$*\" >> '{}/argv'\ncat > /dev/null\n",
                dir.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let data = crate::runner::test_dir();
        let pc = crate::computer::Computer::parse(
            "local",
            data.join("ws").display().to_string(),
            dir.clone(),
            0,
        )
        .unwrap();
        let app = crate::runner::test_app_on(data, pc);
        app.browser
            .store(true, std::sync::atomic::Ordering::Relaxed);
        app.vault
            .save(&app.db, None, "schule", "login",
                &json!({"url":"https://schule.example/login", "username":"benutzer-x9", "password":"pass-1234"}))
            .unwrap();
        let error = app
            .browser_login("bot", "schule", None, None)
            .expect_err("no reply is no login");
        assert!(!error.contains("pass-1234"));
        let argv = std::fs::read_to_string(dir.join("argv")).unwrap();
        assert!(argv.contains("batch --json"), "{argv}");
        assert!(!argv.contains("pass-1234") && !argv.contains("benutzer-x9"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_done_message_never_carries_a_query_or_fragment() {
        assert_eq!(
            without_query("https://a.example/konto?code=geheim&x=1#token=2"),
            "https://a.example/konto"
        );
        assert_eq!(without_query("kaputt?code=1"), "kaputt");
    }

    #[test]
    fn a_login_without_a_website_asks_the_user_once_before_binding_it() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.browser
            .store(true, std::sync::atomic::Ordering::Relaxed);
        app.vault
            .save(
                &app.db,
                None,
                "alt",
                "login",
                &json!({"username":"a","password":"pw-123456"}),
            )
            .unwrap();
        let site = "https://schule.example";
        // No website and no address: the Orbi is told to name it.
        let error = app.browser_login(&bot.id, "alt", None, None).unwrap_err();
        assert!(error.contains("--url"), "{error}");
        // With an address the user is asked (the foreign-site card); nothing is stored.
        let asked = app
            .browser_login(&bot.id, "alt", Some("https://schule.example/login"), None)
            .unwrap();
        assert!(
            matches!(asked, Login::Foreign { site: ref s, .. } if s == site),
            "{asked:?}"
        );
        let entry = app.db.vault_entry_by_name("alt").unwrap();
        assert!(app.vault.values(&entry).unwrap()["url"].is_null());
        // After the user's yes the site is the entry's website (the browser itself is not here).
        let _ = app.browser_login(
            &bot.id,
            "alt",
            Some("https://schule.example/login"),
            Some(site),
        );
        let entry = app.db.vault_entry_by_name("alt").unwrap();
        assert_eq!(app.vault.values(&entry).unwrap()["url"], site);
    }

    #[tokio::test]
    async fn a_login_form_asks_for_the_account_only_and_binds_the_site() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        let form = app
            .secret_form_with(
                &bot.id,
                "moodle",
                "login",
                json!({"site":"https://lernplattform.moodle.schulportal.example"}),
            )
            .unwrap();
        assert!(
            form["message"]
                .as_str()
                .unwrap()
                .contains("du wirst geweckt")
        );
        let id = form["messageId"].as_i64().unwrap();
        let card = app.db.message(id).unwrap().card.unwrap();
        assert_eq!(card["fields"], json!(["username", "password"]));
        assert_eq!(
            card["site"],
            "https://lernplattform.moodle.schulportal.example"
        );
        let with_totp = app
            .secret_form_with(&bot.id, "x", "login", json!({"extraFields":["totp","url"]}))
            .unwrap();
        let card = app
            .db
            .message(with_totp["messageId"].as_i64().unwrap())
            .unwrap()
            .card
            .unwrap();
        assert_eq!(card["fields"], json!(["username", "password", "totp"]));
        // Filling it saves the bound website and wakes the Orbi.
        let before = app
            .db
            .messages_page(&bot.id, None, 80, None)
            .iter()
            .filter(|m| m.role == "event")
            .count();
        app.fill_secure_form(id, &json!({"username":"a@b.de","password":"pw-123456"}))
            .unwrap();
        let entry = app.db.vault_entry_by_name("moodle").unwrap();
        let values = app.vault.values(&entry).unwrap();
        assert_eq!(
            values["url"],
            "https://lernplattform.moodle.schulportal.example"
        );
        assert!(values["sites"].is_null());
        let events: Vec<_> = app
            .db
            .messages_page(&bot.id, None, 80, None)
            .into_iter()
            .filter(|m| m.role == "event")
            .collect();
        assert_eq!(events.len(), before + 1);
        assert!(events.iter().any(|m| {
            m.text
                .contains("botctl browser login moodle --url https://lernplattform.moodle.schulportal.example")
        }));
    }

    #[test]
    fn an_address_is_visible_and_its_facts_stay_short() {
        let app = crate::runner::test_app();
        let values = json!({
            "name": "Anna Musterfrau", "street": "Lindenweg 12", "zip": "80331", "city": "München",
            "country": "Deutschland", "phone": "+49 151 2345678", "email": "anna@example.com"
        });
        let entry = app
            .vault
            .save(&app.db, None, "Zuhause", "address", &values)
            .unwrap();
        let text = "Anna Musterfrau, Lindenweg 12, 80331 München, Deutschland, +49 151 2345678, anna@example.com";
        // ADR 31 D4: the whole address is visible, the Orbi types it into the shop.
        assert_eq!(app.vault.mask(text), text);
        let facts = app.vault.public_facts(&app.db, &entry.id).unwrap();
        assert_eq!(facts["city"], "München");
        assert!(facts.get("street").is_none() && facts.get("email").is_none());
    }

    #[test]
    fn an_edit_keeps_empty_fields_and_null_clears_one() {
        let app = crate::runner::test_app();
        let values = json!({"name": "Anna", "street": "Weg 1", "zip": "10115", "city": "Berlin", "phone": "+49 30 1"});
        let entry = app
            .vault
            .save(&app.db, None, "Büro", "address", &values)
            .unwrap();
        let update = json!({"street": "", "city": "Potsdam", "phone": null});
        app.vault
            .save(&app.db, Some(&entry.id), "Büro", "address", &update)
            .unwrap();
        let saved = app
            .vault
            .values(&app.db.vault_entry(&entry.id).unwrap())
            .unwrap();
        assert_eq!(saved["street"], "Weg 1", "an empty text keeps the value");
        assert_eq!(saved["city"], "Potsdam");
        assert!(saved.get("phone").is_none(), "null removes the field");
        // Other value types are still refused.
        let refused = app.vault.save(
            &app.db,
            Some(&entry.id),
            "Büro",
            "address",
            &json!({"zip": 10115}),
        );
        assert!(refused.is_err());
    }

    #[test]
    fn a_card_keeps_its_code_encrypted_and_only_says_that_it_has_one() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        let open = || Vault::open(Path::new("."), &"07".repeat(32), &db).unwrap();
        let vault = open();
        let card = json!({"number":"4242424242424242","expiry":"12/99","holder":"Demo","cvc":"123","cvv":"999"});
        let new = vault.save(&db, None, "New", "payment_card", &card).unwrap();
        drop(vault);
        let vault = open();
        let payload = |id: &str| vault.decrypt_payload(&db.vault_entry(id).unwrap()).unwrap();
        assert_eq!(
            payload(&new.id),
            json!({"number":"4242424242424242","expiry":"12/99","holder":"Demo","cvc":"123"})
        );
        assert!(
            !db.vault_entry(&new.id)
                .unwrap()
                .ciphertext
                .windows(3)
                .any(|w| w == b"123")
        );
        let facts = vault.public_facts(&db, &new.id).unwrap();
        assert_eq!(facts["hasCvc"], true);
        assert!(!facts.to_string().contains("\"123\""), "{facts}");
        vault
            .save(
                &db,
                Some(&new.id),
                "New",
                "payment_card",
                &json!({"cvc":null}),
            )
            .unwrap();
        assert!(payload(&new.id).get("cvc").is_none());
        assert_eq!(vault.public_facts(&db, &new.id).unwrap()["hasCvc"], false);
    }

    #[test]
    fn a_payment_card_masks_its_numbers_not_its_holder_and_shows_only_four_digits() {
        let app = crate::runner::test_app();
        let values = json!({"number": "4242 4242 4242 4242", "holder": "Anna Musterfrau", "expiry": "12/30", "cvc": "123"});
        let entry = app
            .vault
            .save(&app.db, None, "Testkarte", "payment_card", &values)
            .unwrap();
        let stored = app
            .vault
            .values(&app.db.vault_entry(&entry.id).unwrap())
            .unwrap();
        assert_eq!(stored["cvc"], "123");
        // Not masked: 3 digits would blank out prices and years.
        assert_eq!(app.vault.mask("123 Euro"), "123 Euro");
        let masked = app.vault.mask("4242 4242 4242 4242 für Anna Musterfrau");
        assert!(!masked.contains("4242 4242"), "{masked}");
        assert!(
            masked.contains("Musterfrau"),
            "the holder is a name: {masked}"
        );
        let facts = app.vault.public_facts(&app.db, &entry.id).unwrap();
        assert_eq!(facts["last4"], "4242");
        assert_eq!(facts["brand"], "visa");
        assert!(!facts.to_string().contains("4242 4242"));
    }

    #[test]
    fn the_card_scheme_comes_from_the_first_digits() {
        for (number, scheme) in [
            ("4242424242424242", Some("visa")),
            ("5555555555554444", Some("mastercard")),
            ("2223003122003222", Some("mastercard")),
            ("378282246310005", Some("americanexpress")),
            ("6011111111111117", Some("discover")),
            ("3566002020360505", Some("jcb")),
            ("30569309025904", Some("dinersclub")),
            ("9999999999999999", None),
            ("", None),
        ] {
            assert_eq!(super::card_scheme(number), scheme, "{number}");
        }
    }

    #[test]
    fn existing_kinds_keep_full_masking_and_an_address_form_names_its_fields() {
        let app = crate::runner::test_app();
        let bot = app.db.create_bot("Orbi", None, "claude", None, None, true);
        app.vault
            .save(
                &app.db,
                None,
                "Schule",
                "login",
                &json!({"username": "Max Muster", "password": "geheim-9999"}),
            )
            .unwrap();
        let masked = app.vault.mask("Max Muster nutzt geheim-9999");
        // The user name is the user's own account name; the password stays masked.
        assert!(
            masked.contains("Max Muster") && !masked.contains("geheim-9999"),
            "{masked}"
        );
        let form = app.secret_form(&bot.id, "Zuhause", "address").unwrap();
        let card = app
            .db
            .message(form["messageId"].as_i64().unwrap())
            .unwrap()
            .card
            .unwrap();
        assert_eq!(
            card["fields"],
            json!(["name", "street", "zip", "city", "country", "phone", "email"])
        );
    }

    #[test]
    fn a_new_website_or_authenticator_key_must_be_usable() {
        for good in [
            "https://example.com/login",
            "example.com",
            "http://nas",
            "localhost:8080",
            "http://[::1]/",
        ] {
            assert!(check_login_value("url", good).is_ok(), "{good}");
        }
        for bad in [
            "das ist keine adresse",
            "beispiel",
            "ftp://example.com",
            "https://",
            "http:/example",
        ] {
            assert_eq!(
                check_login_value("url", bad),
                Err(URL_INVALID.into()),
                "{bad}"
            );
        }
        assert!(check_login_value("totp", "JBSW Y3DP EHPK 3PXP").is_ok());
        for bad in ["!!!abc", "a", "1890", "otpauth://totp/x?secret=JBSWY3DP"] {
            assert_eq!(
                check_login_value("totp", bad),
                Err(TOTP_INVALID.into()),
                "{bad}"
            );
        }
    }

    fn key_dir(name: &str) -> (PathBuf, Db) {
        let dir = std::env::temp_dir().join(format!("ob-key-{name}-{}", crate::short_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("test.sqlite")).unwrap();
        (dir, db)
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.starts_with("vault.key"))
            .collect();
        names.sort();
        names
    }

    /// The disk was full, or the power went, while the first start wrote the key.
    #[test]
    fn a_half_written_key_file_never_blocks_an_empty_vault() {
        for half in ["", "0707", "nicht der Schl\u{fc}ssel"] {
            let (dir, db) = key_dir("half");
            std::fs::write(dir.join("vault.key"), half).unwrap();
            let vault = Vault::open(&dir, "", &db).unwrap();
            vault
                .save(&db, None, "WLAN", "note", &json!({"value":"erfunden-1234"}))
                .unwrap();
            // The old file is put aside, not deleted.
            let names = files(&dir);
            assert_eq!(names.len(), 2, "{names:?}");
            assert_eq!(std::fs::read_to_string(dir.join(&names[1])).unwrap(), half);
            // The next start opens what was saved.
            let again = Vault::open(&dir, "", &db).unwrap();
            assert_eq!(
                again.value_by_name(&db, "WLAN", "value").unwrap(),
                "erfunden-1234"
            );
            assert_eq!(files(&dir), names);
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Only the database came back from a backup, the file is damaged, or another key was set.
    #[test]
    fn without_its_key_the_vault_is_locked_and_nothing_is_replaced() {
        let (dir, db) = key_dir("lost");
        let file = dir.join("vault.key");
        let note = json!({"value":"erfunden-1234"});
        let first = Vault::open(&dir, "", &db).unwrap();
        let id = first.save(&db, None, "WLAN", "note", &note).unwrap().id;
        let right = std::fs::read(&file).unwrap();
        let stored = db.vault_entry(&id).unwrap().ciphertext;
        let locked = |configured: &str| {
            let vault = Vault::open(&dir, configured, &db).expect("the server starts");
            let entry = db.vault_entry(&id).unwrap();
            assert_eq!(vault.values(&entry).unwrap_err(), UNREADABLE);
            // Neither a new entry nor a new value over the one that cannot be read.
            for id in [None, Some(id.as_str())] {
                let name = if id.is_some() { "WLAN" } else { "Neu" };
                let refused = vault.save(&db, id, name, "note", &note).err();
                assert_eq!(refused.as_deref(), Some(UNREADABLE));
            }
            assert_eq!(db.vault_entry(&id).unwrap().ciphertext, stored);
            assert_eq!(db.vault_entries().len(), 1);
            vault
        };
        std::fs::remove_file(&file).unwrap();
        locked("");
        assert!(files(&dir).is_empty(), "no new key next to entries");
        std::os::unix::fs::symlink(dir.join("weg"), &file).unwrap();
        locked("");
        assert!(std::fs::symlink_metadata(&file).unwrap().is_symlink());
        std::fs::remove_file(&file).unwrap();
        for damaged in ["".to_string(), "kaputt".into(), "09".repeat(32)] {
            std::fs::write(&file, &damaged).unwrap();
            locked("");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), damaged);
            assert_eq!(files(&dir), ["vault.key"]);
        }
        std::fs::write(&file, &right).unwrap();
        locked(&"09".repeat(32));
        locked("zu kurz");
        // The right key is back: everything is there.
        let vault = Vault::open(&dir, "", &db).unwrap();
        assert_eq!(
            vault.value_by_name(&db, "WLAN", "value").unwrap(),
            "erfunden-1234"
        );
        // Or it is lost for good: the user deletes the entry and the vault works again.
        std::fs::remove_file(&file).unwrap();
        let vault = locked("");
        vault.delete(&db, &id).unwrap();
        vault.save(&db, None, "Neu", "note", &note).unwrap();
        assert_eq!(files(&dir), ["vault.key"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn one_damaged_entry_leaves_the_others_readable_and_masked() {
        let (dir, db) = key_dir("one");
        let vault = Vault::open(&dir, "", &db).unwrap();
        for name in ["Gut", "Kaputt"] {
            let note = json!({"value":format!("erfunden-{name}")});
            vault.save(&db, None, name, "note", &note).unwrap();
        }
        let mut entry = db.vault_entry_by_name("Kaputt").unwrap();
        entry.ciphertext[0] ^= 1;
        db.put_vault_entry(&entry).unwrap();
        let vault = Vault::open(&dir, "", &db).unwrap();
        assert!(vault.values(&entry).is_err());
        assert_eq!(vault.mask("erfunden-Gut"), "••••••");
        vault
            .save(&db, None, "Neu", "note", &json!({"value":"erfunden-neu"}))
            .unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }
}
