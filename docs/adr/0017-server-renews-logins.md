# 17. The server renews the logins

Date: 2026-12-01 · Status: accepted, superseded by [ADR 37](0037-claude-code-keeps-its-login.md) for Claude Code · Decided by: the maintainer ("Soll der Server die Anmeldung künftig selbst erneuern?" – "Ja, bauen")

## Context

Claude Code and Codex rotate the refresh token on every renewal. Each Orbi had its own copy of
the program's login; when one Orbi renewed its copy, the others held a used-up grant and were
signed out (2026-12-01). Taking an Orbi's renewed file back and handing it to the others
was built and removed again: an Orbi writes its home freely, nothing in the file proves its
account, so one Orbi could have signed all others into another account.

## Decision

- The login home (`DATA_DIR/auth/<program>/home`) is the one source. The server renews it itself
  (`crates/server/src/refresh.rs`), with the request the installed program sends: Claude Code
  (2.1.333) at `platform.claude.com/v1/oauth/token`, Codex (0.172.0) at
  `auth.openai.com/oauth/token`, each with its own public client id.
- When: Claude Code renews only an expired 8-hour access token, the server renews with less than
  4 hours left; Codex renews after 8 days or 5 minutes before its 10-day access token ends, the
  server after 4 days or with less than 5 days left. So an Orbi normally never renews itself.
- Only while no Orbi of that program runs (a running one holds the old refresh token); a run
  that starts meanwhile waits for the renewal. Checked before and after every run and every
  5 minutes.
- Rule: the server hands out only a token pair it received itself from the provider in the same
  call, with the account taken from the provider (Claude: `/api/oauth/profile` with the new access
  token; Codex: the id token in the answer) and equal to the login home's own account. It never
  copies bytes out of an Orbi's folder. An Orbi's newer copy may only offer its refresh token to
  try, newest first and before the login home's own (which an Orbi that renewed itself has used
  up; sending a used token first could make the provider revoke the whole grant).
- The answer is stored in the login home (fsync, rename) before any copy goes out; then every
  older copy gets it (ADR 14, login copies).
- The answer for the login home's own token is stored without an account check (the server wrote
  that file), so a failing profile call never throws away a token the provider already rotated.
  An Orbi's token counts only with the provider's account (asked up to three times). At most the
  two newest Orbi tokens are tried; tokens the server used up are remembered (hashes) and never
  offered again. No renewal while a sign-in is open; the answer is dropped if a sign-out or a new
  sign-in changed the login meanwhile.
- Only `invalid_grant` and the refresh-token-reused/expired/invalidated answers count as refused:
  the program is marked for a new sign-in once, and that login is not tried again until a new
  sign-in changes it. A program that runs on its own API key is not marked; when the key is
  deleted, the login is tried once more. Any other failure backs off 5 minutes. Never a loop, no
  redirects.
- Cursor and Antigravity are not renewed by the server.

## Consequences

- The server talks to the providers' token endpoints with the user's own tokens, as the programs
  do. `OAUTH_CLAUDE_TOKEN_URL`, `OAUTH_CLAUDE_PROFILE_URL` and `OAUTH_CODEX_TOKEN_URL` point it at
  a fake in tests.
- A run longer than the remaining access token time (4 hours for Claude) can still make an Orbi
  renew itself; the next server renewal then offers that Orbi's token first.
- A program update may change the endpoint, client id or request; check them again then.
