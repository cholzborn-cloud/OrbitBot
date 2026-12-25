# 37. Claude Code keeps its own login

Date: 2026-12-22 · Status: built, the sign-in with an account and its renewal wait for a test with a real account, supersedes [ADR 17](0017-server-renews-logins.md) for Claude Code · Decided by: the maintainer ("API key" and "Account" as equal choices)

## Context

OrbitBot handled the tokens of the Claude account itself. It ran `claude setup-token`, read the token from the output,
kept it in the vault and gave it to every run. An older login file was renewed by the server at Anthropic's token endpoint
with Claude Code's client id (ADR 17). Anthropic's rules
([Legal and compliance](https://code.claude.com/docs/en/legal-and-compliance.md), read 2026-12-22) say that developers "may not
collect, store, or intermediate Claude.ai credentials or session tokens". They do not stop a user from signing in to the
unmodified Claude Code, also when a platform hosts it for him.

ADR 17 and the setup token existed for a reason that stays: Claude Code changes the refresh token with every renewal. With a
copy per Orbi, the first one that renews signs all others out.

## Decision

- **The sign-in is Claude Code's own**: `claude auth login` in the login container. OrbitBot shows its link and passes the
  code the user pastes to it, like a terminal. `claude setup-token` is gone.
- **One login folder, written only by Claude Code**: `DATA_DIR/auth/claude/login` (0700), named to Claude Code with
  `CLAUDE_SECURESTORAGE_CONFIG_DIR`. OrbitBot checks that a file is there and never opens it. No copy, no vault entry, no
  renewal by the server; `refresh.rs` is for Codex only.
- **Orbis read that folder and cannot write it**: a read-only mount at `/run/orbitbot/claude-login`, only in containers of
  Orbis that use Claude Code. Sessions, settings and hooks stay in each Orbi's own `~/.claude`, so Orbis stay apart, and none
  can delete the login or swap it for another account.
- **Claude Code renews its login in one place.** It renews an access token only in its last five minutes, when a command needs
  it. The server runs `claude -p /usage` for that, with the folder writable (about a second, no model): before a run and every
  3 to 4 minutes while an Orbi works with Claude Code, never without work. A run whose folder is read-only sends no refresh token,
  so it cannot use one up. `claude auth status` is not enough: with an ended access token it renewed in some homes and not in
  others.
- **Status and account** (e-mail, plan, organisation) come from the answer of `claude auth status --json`. **Sign-out** is
  `claude auth logout`; a file it leaves behind is deleted.
- **The user's claude.ai connectors stay out** (`ENABLE_CLAUDEAI_MCP_SERVERS=false`): a setup token could not reach them, a
  full login could. An Orbi has only the apps connected in OrbitBot.
- **An API key** stays in the vault as before. Setup and settings show "Account" and "API key" as two equal choices. The key
  field refuses an account token (`sk-ant-oat…`). A new sign-in replaces a stored key, a stored key replaces nothing.

## Existing installations

- A stored setup token keeps working until the next sign-in or sign-out, which deletes it. It shows as an account
  (`via: "token"`), with "Sign in again".
- A login file of an older version is moved, unread, into the login folder at the start of the server, and the copies in the
  homes are deleted. If Claude Code does not report it as signed in there, everything stays and the next start tries again.
- The containers of Orbis that use Claude Code are made anew once, for the mount. Their state stays.

## What we compared

| Way | Result with Claude Code 2.1.347 and a fake provider |
| --- | --- |
| A copy per Orbi | Four runs with an ended token: one works, three are signed out |
| A link to one file | The same; the renewal replaces the link with a file |
| `CLAUDE_CONFIG_DIR` shared by all | Documented, but shares sessions, settings and hooks between Orbis |
| The login folder, writable for all | Four runs, one renewal, all work; but one Orbi can delete or swap everybody's login |
| **The login folder, read-only for Orbis** | No refresh token sent by a run; the one writable place renews; running Orbis take over the new token |
| A sign-in per Orbi | Only documented means and the clearest separation, but a sign-in for every Orbi |

## Limits, said plainly

- **Straight on a Mac this does not work**: there the sign-in is `claude setup-token` again ([ADR 38](0038-straight-on-the-mac.md)).
- **This is not a legal opinion.** OrbitBot no longer reads, stores or renews a Claude token. Still open to reading are: passing the
  link and the code between user and program, one login used by several Orbis, and "ordinary use" for Orbis that work by
  schedule. Whoever hosts OrbitBot for others also needs Anthropic's Commercial Terms. The API key has none of these questions.
- **A sign-in ends on a fixed date**, using it does not move that date; a setup token held for a year. Settings show the date
  ("Valid until"), after it the user signs in again.
- **`CLAUDE_SECURESTORAGE_CONFIG_DIR` is not documented.** If a version drops it, a sign-in ends with "left no
  credentials" and runs say "not signed in"; no login is lost or used up. Then the way is a sign-in per Orbi or
  `CLAUDE_CONFIG_DIR`.
- **An Orbi can still read the login**, as it could read the token before. A full login can do more than a setup token (profile,
  sessions). Read-only stops deleting and swapping, not reading. A token that an Orbi prints is masked in chats and logs by
  its form, because OrbitBot does not know its value.
- Tested with invented tokens on macOS, and on a test server with Docker where Orbis worked with a real account whose token was
  put into the login folder by hand. `claude auth login`, the renewal by Claude Code and the sign-out have not been run with a
  real account yet.
- With `COMPUTER=local` (development) Orbis share the server's user, so the folder is writable for them. Over SSH the user signs in
  on that computer; nothing changes there.
