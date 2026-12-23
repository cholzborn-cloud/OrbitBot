//! The server renews the Codex login itself, in the login home.
//!
//! The provider rotates the refresh token on every renewal. When an Orbi renewed its own copy,
//! the others were left with a used-up grant and got signed out. Now the server renews the
//! login home before an Orbi would (four of its eight days since the last renewal), stores the
//! answer first, and hands that copy to every Orbi (`App::sync_auth`). Rule: the server hands out
//! only a token pair it received itself from the provider in the same call, with the account
//! checked from that call; it never copies bytes out of an Orbi's folder. An Orbi's newer copy may
//! only offer a refresh token to try (an Orbi that renewed itself holds the only valid one).
//! Claude Code renews its own login (`App::check_claude_login`, ADR 37). Cursor and Antigravity are
//! not renewed here.

use std::time::Duration;

use serde_json::{Value, json};

/// What one renewal call ended with.
#[derive(Debug)]
pub enum Failure {
    /// The provider refused this refresh token (used up, revoked, expired).
    Rejected(String),
    /// Network or provider trouble: try again later, do not try other tokens now.
    Transient(String),
}

/// The programs the server renews.
pub fn renews(harness: &str) -> bool {
    harness == "codex"
}

/// Whether the login in `bytes` should be renewed at `now_ms`, well before the program would
/// renew it itself. Unreadable files are not due (nothing to renew from).
pub fn due(harness: &str, bytes: &[u8], now_ms: i64) -> bool {
    let Ok(v) = serde_json::from_slice::<Value>(bytes) else {
        return false;
    };
    match harness {
        // Codex renews after 8 days since `last_refresh` or 5 minutes before its access token
        // (10 days) ends; renew after 4 days or with less than 5 days left.
        "codex" => {
            let last = v["last_refresh"]
                .as_str()
                .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                .map(|t| t.timestamp_millis());
            let expires = v
                .pointer("/tokens/access_token")
                .and_then(Value::as_str)
                .and_then(jwt_claims)
                .and_then(|c| c["exp"].as_i64())
                .map(|s| s * 1000);
            last.is_none_or(|t| now_ms - t > 4 * 86_400_000)
                || expires.is_some_and(|e| e - now_ms < 5 * 86_400_000)
        }
        _ => false,
    }
}

/// The refresh token stored in a login file.
pub fn refresh_token(harness: &str, bytes: &[u8]) -> Option<String> {
    let v: Value = serde_json::from_slice(bytes).ok()?;
    let path = match harness {
        "codex" => "/tokens/refresh_token",
        _ => return None,
    };
    v.pointer(path)?
        .as_str()
        .filter(|t| !t.is_empty())
        .map(String::from)
}

/// The account of the login home's own file. Only the server writes there (sign-in and this
/// renewal), so this is the account every renewal must keep.
pub fn login_account(harness: &str, bytes: &[u8]) -> Option<String> {
    let v: Value = serde_json::from_slice(bytes).ok()?;
    let path = match harness {
        "codex" => "/tokens/account_id",
        _ => return None,
    };
    v.pointer(path)?
        .as_str()
        .filter(|t| !t.is_empty())
        .map(String::from)
}

/// The claims of a JWT, without checking its signature: only used on tokens the provider just
/// sent over TLS, or for expiry times.
pub(crate) fn jwt_claims(token: &str) -> Option<Value> {
    let payload = token.split('.').nth(1)?.replace('-', "+").replace('_', "/");
    serde_json::from_slice(&crate::text::base64_decode(&payload)?).ok()
}

/// The new login file: the old one with the fields the program itself writes after a renewal
/// (the tokens and `last_refresh`).
pub fn apply(harness: &str, old: &[u8], answer: &Value, now_ms: i64) -> Option<Vec<u8>> {
    let mut v: Value = serde_json::from_slice(old).ok()?;
    let text = |key: &str| answer[key].as_str().filter(|s| !s.is_empty());
    match harness {
        "codex" => {
            let t = v.get_mut("tokens")?;
            t["access_token"] = json!(text("access_token")?);
            if let Some(token) = text("id_token") {
                t["id_token"] = json!(token);
            }
            if let Some(token) = text("refresh_token") {
                t["refresh_token"] = json!(token);
            }
            let at = chrono::DateTime::from_timestamp_millis(now_ms)?;
            v["last_refresh"] = json!(at.to_rfc3339_opts(chrono::SecondsFormat::Micros, true));
        }
        _ => return None,
    }
    serde_json::to_vec_pretty(&v).ok()
}

/// The result of one renewal round.
#[derive(Debug, Default)]
pub struct Outcome {
    /// The new login file, from the provider's answer with the right account.
    pub login: Option<Vec<u8>>,
    /// The refresh tokens this round used up (the provider rotated them): never offer them again.
    pub used: Vec<String>,
    /// The login home's own refresh token was refused: a new sign-in is needed.
    pub own_rejected: bool,
    /// A network or provider problem stopped the round.
    pub transient: bool,
}

/// One renewal round. `candidates` are refresh tokens of newer Orbi copies, newest first; the
/// login home's own token comes last (when an Orbi renewed itself, the home's token is already
/// used up, and sending a used token first can make a provider revoke the whole grant). An
/// answer for the home's own token is the login's own (the server wrote that file). An answer
/// for an Orbi's token counts only when the provider says it is `expected`'s account (`account`).
pub fn renew(
    harness: &str,
    login: &[u8],
    expected: &str,
    candidates: &[String],
    now_ms: i64,
    mut call: impl FnMut(&str) -> Result<Value, Failure>,
    account: impl Fn(&Value) -> Option<String>,
) -> Outcome {
    let mut outcome = Outcome::default();
    let Some(own) = refresh_token(harness, login) else {
        return outcome;
    };
    let mut tried = Vec::new();
    for token in candidates.iter().chain(std::iter::once(&own)) {
        if tried.contains(token) {
            continue;
        }
        tried.push(token.clone());
        let answer = match call(token) {
            Ok(answer) => answer,
            Err(Failure::Rejected(why)) => {
                warn!("auth", "{harness}: renewal refused: {why}");
                outcome.own_rejected |= *token == own;
                continue;
            }
            Err(Failure::Transient(why)) => {
                warn!("auth", "{harness}: renewal failed for now: {why}");
                outcome.transient = true;
                return outcome;
            }
        };
        outcome.used.push(token.clone());
        let same_account = *token == own || account(&answer).as_deref() == Some(expected);
        if !same_account {
            warn!(
                "auth",
                "{harness}: an Orbi's renewal was not this login's account; dropped"
            );
            continue;
        }
        outcome.login = apply(harness, login, &answer, now_ms);
        if outcome.login.is_none() {
            error!(
                "auth",
                "{harness}: the provider's renewal answer could not be read"
            );
            outcome.transient = true;
        }
        return outcome;
    }
    outcome
}

/// Token endpoint and client id as the installed Codex uses them (0.172.0). Tests point it at a
/// fake with the variable.
fn endpoint() -> (String, &'static str) {
    (
        std::env::var("OAUTH_CODEX_TOKEN_URL")
            .unwrap_or_else(|_| "https://auth.openai.com/oauth/token".into()),
        "app_EMoamEEZ73f0CkXaXp7hrann",
    )
}

fn client() -> Result<reqwest::blocking::Client, Failure> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        // A token goes only to the URL named here, never where a redirect points.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| Failure::Transient(e.to_string()))
}

/// One renewal call to the provider, with the request the program itself sends.
pub fn call(token: &str) -> Result<Value, Failure> {
    let (url, client_id) = endpoint();
    let body = json!({"grant_type":"refresh_token", "client_id":client_id, "refresh_token":token, "refresh_reason":"scheduled"});
    let response = client()?
        .post(url)
        .json(&body)
        .send()
        .map_err(|e| Failure::Transient(e.without_url().to_string()))?;
    let status = response.status();
    let text = response.text().unwrap_or_default();
    if status.is_success() {
        return serde_json::from_str(&text).map_err(|e| Failure::Transient(e.to_string()));
    }
    // A short reason for the log, never the body itself (it may echo a token).
    let reason = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| {
            v["error"]
                .as_str()
                .or_else(|| v.pointer("/error/type").and_then(Value::as_str))
                .or_else(|| v.pointer("/error/code").and_then(Value::as_str))
                .map(String::from)
        })
        .unwrap_or_default();
    // Only a refused grant means the token is gone; any other answer (a request this server got
    // wrong, a changed client id, a rate limit, an outage) must never sign the program out.
    if matches!(
        reason.as_str(),
        "invalid_grant"
            | "refresh_token_reused"
            | "refresh_token_expired"
            | "refresh_token_invalidated"
    ) {
        Err(Failure::Rejected(format!("{status} {reason}")))
    } else {
        Err(Failure::Transient(format!("{status} {reason}")))
    }
}

/// The account a provider answer belongs to: the id token as it came from the provider.
pub fn account(answer: &Value) -> Option<String> {
    answer["id_token"]
        .as_str()
        .and_then(jwt_claims)?
        .pointer("/https:~1~1api.openai.com~1auth/chatgpt_account_id")?
        .as_str()
        .map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64url(text: &str) -> String {
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut out = String::new();
        for chunk in text.as_bytes().chunks(3) {
            let n = chunk
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
            for i in 0..=chunk.len() {
                out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
            }
        }
        out
    }

    fn jwt(claims: Value) -> String {
        format!("h.{}.s", b64url(&claims.to_string()))
    }

    const NOW: i64 = 1_800_000_000_000;

    fn codex(refresh: &str, days_ago: i64, exp_days: i64) -> Vec<u8> {
        let last = chrono::DateTime::from_timestamp_millis(NOW - days_ago * 86_400_000)
            .unwrap()
            .to_rfc3339_opts(chrono::SecondsFormat::Micros, true);
        json!({"OPENAI_API_KEY":null,"auth_mode":"chatgpt","tokens":{"id_token":"i0",
            "access_token":jwt(json!({"exp":(NOW / 1000) + exp_days * 86_400})),
            "refresh_token":refresh,"account_id":"acc-me"},"last_refresh":last})
        .to_string()
        .into_bytes()
    }

    #[test]
    fn renewal_is_due_well_before_the_program_would_renew() {
        assert!(!due("codex", &codex("r", 1, 9), NOW));
        assert!(due("codex", &codex("r", 5, 9), NOW));
        assert!(due("codex", &codex("r", 1, 4), NOW));
        assert!(!due("cursor", b"{}", NOW));
        assert!(!due("codex", b"not json", NOW));
    }

    #[test]
    fn the_server_never_renews_claude_codes_login() {
        // Claude Code does that itself (ADR 37): no token of a Claude account is read or sent here.
        let login = br#"{"claudeAiOauth":{"accessToken":"a","refreshToken":"r","expiresAt":1,"accountUuid":"u"}}"#;
        assert!(!renews("claude") && !due("claude", login, NOW));
        assert_eq!(refresh_token("claude", login), None);
        assert_eq!(login_account("claude", login), None);
        assert!(apply("claude", login, &json!({"access_token":"a1"}), NOW).is_none());
    }

    #[test]
    fn the_answer_is_written_the_way_the_program_writes_it() {
        let old = codex("r0", 5, 9);
        let answer = json!({"id_token":"i1","access_token":"a1","refresh_token":"r1"});
        let new: Value =
            serde_json::from_slice(&apply("codex", &old, &answer, NOW).unwrap()).unwrap();
        assert_eq!(new["tokens"]["refresh_token"], "r1");
        assert_eq!(new["tokens"]["id_token"], "i1");
        assert_eq!(new["tokens"]["account_id"], "acc-me");
        assert_eq!(new["auth_mode"], "chatgpt");
        assert!(new["last_refresh"].as_str().unwrap().ends_with('Z'));
        // No new refresh token in the answer: the old one stays.
        let kept = apply("codex", &old, &json!({"access_token":"a1"}), NOW).unwrap();
        assert_eq!(refresh_token("codex", &kept).as_deref(), Some("r0"));
        // An answer without an access token changes nothing.
        assert!(apply("codex", &old, &json!({"refresh_token":"x"}), NOW).is_none());
    }

    #[test]
    fn newer_orbi_tokens_go_first_and_only_the_logins_own_account_is_handed_out() {
        let login = codex("own", 5, 9);
        let ok = |token: &str| json!({"access_token":format!("a-{token}"),"refresh_token":format!("n-{token}")});
        let me = |_: &Value| Some("acc-me".to_string());
        let round = |candidates: &[&str],
                     call: &mut dyn FnMut(&str) -> Result<Value, Failure>,
                     account: &dyn Fn(&Value) -> Option<String>| {
            let candidates: Vec<String> = candidates.iter().map(|c| c.to_string()).collect();
            renew("codex", &login, "acc-me", &candidates, NOW, call, account)
        };
        let stored = |out: Outcome| refresh_token("codex", &out.login.unwrap());
        // The newest candidate works and is the same account: the home's used token is never sent.
        let mut sent = Vec::new();
        let out = round(
            &["orbi-new", "orbi-old"],
            &mut |t| {
                sent.push(t.to_string());
                Ok(ok(t))
            },
            &me,
        );
        assert_eq!(sent, ["orbi-new"]);
        assert_eq!(out.used, ["orbi-new"]);
        assert_eq!(stored(out).as_deref(), Some("n-orbi-new"));
        // A candidate of another account (a forged file) or of an unknown one is dropped; the
        // home's own answer is stored without asking (the server wrote that file).
        for account in [Some("acc-other".to_string()), None] {
            let mut sent = Vec::new();
            let out = round(
                &["forged"],
                &mut |t| {
                    sent.push(t.to_string());
                    Ok(ok(t))
                },
                &|_| account.clone(),
            );
            assert_eq!(sent, ["forged", "own"]);
            assert_eq!(stored(out).as_deref(), Some("n-own"));
        }
        // Every token refused, the home's own too: a new sign-in is needed.
        let out = round(
            &["orbi"],
            &mut |_| Err(Failure::Rejected("400 invalid_grant".into())),
            &me,
        );
        assert!(out.login.is_none() && out.own_rejected && !out.transient);
        // A network problem stops the round at once and is no sign-out.
        let mut calls = 0;
        let out = round(
            &["orbi"],
            &mut |_| {
                calls += 1;
                Err(Failure::Transient("timeout".into()))
            },
            &me,
        );
        assert!(calls == 1 && out.transient && !out.own_rejected && out.login.is_none());
        // Only another account answers and the home's token is refused: nothing is handed out.
        let out = round(
            &["orbi"],
            &mut |t| match t {
                "own" => Err(Failure::Rejected("invalid_grant".into())),
                _ => Ok(ok(t)),
            },
            &|_| Some("acc-other".into()),
        );
        assert!(out.login.is_none() && out.own_rejected);
        assert_eq!(out.used, ["orbi"]);
    }

    #[test]
    fn the_account_comes_from_the_id_token_the_provider_sent() {
        let answer = json!({"access_token":"a","id_token":jwt(json!({"https://api.openai.com/auth":{"chatgpt_account_id":"acc-9"}}))});
        assert_eq!(account(&answer).as_deref(), Some("acc-9"));
        assert_eq!(account(&json!({"access_token":"a"})), None);
    }
}
