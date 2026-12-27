# 24. Orbis use the app like the user

Date: 2026-12-07 · Status: accepted · Decided by: the maintainer ("Orbis die gesamte App beibringen, sie
dürfen alles, was ein Nutzer kann, und haben eine Anleitung, die sich mit neuen Features aktualisiert")

## Context

An Orbi could only do what `botctl` had a command for. Asked to make a planning group, the primary
Orbi made two Orbis and then had to tell the user to make the group in the app themselves.

## Decision

- `botctl app METHOD PATH [JSON]` reaches every user route through `/api/orbi/app/*` (docs/api.md,
  "Orbi routes"). The Orbi token still opens no user route directly.
- Every user route has one class in `crates/server/src/app_bridge.rs`: free, only after an approval card,
  or never. A unit test fails when a route has no class, so a new feature cannot ship without that
  decision.
- **Free:** reading the app, groups, Orbis, routines, skills, plugins (connect makes a link the user
  opens), stop, pause, uploads into the own chat. Of an own MCP server an Orbi reads only scheme, host
  and port of the address and no arguments, because a key may stand in them.
- **Card:** every deletion, resetting or wiping a computer, clearing a chat, settings, the instructions for
  all Orbis, check-ins, installing programs, adding an MCP server, and changing the Orbi itself (free since
  2026-12-16, see the last note). Always a card, also when the user's message named the action, and the card
  shows the request body (review 2026-12-07: a word like "lösch" must not cover deleting an Orbi).
- **Never** (the user decides these, the maintainer's reading of "alles" by the agent): deciding
  approvals or approval rules, secrets, the vault, sign-ins and program keys, sending drafts, writing
  messages or reactions in the user's name, taking over a screen, reading another Orbi's direct chat,
  files, log or memory, the search over all chats, the steps of runs, deleting itself or the primary
  Orbi, and setting who the primary Orbi is. A path with `%`, `.`, `..` or an empty part, and a
  `/bots/{id}` path naming no Orbi, are refused before anything runs.
- The guide is `docs/api.md`, compiled into the server (`botctl app guide [topic]`), with the class of each
  route on top. docs/api.md already has to change with every route (a test checks it), so the guide
  updates itself. Each bridged call goes into the Orbi's work log.

## Consequences

- `tower` is now a direct dependency of the server; it was already built as part of axum.
- `share/prompts/modules/team-profil.md` teaches `botctl app`; the line "Du änderst dich nicht selbst"
  then said: only after a card (without one since 2026-12-16, see the last note).

- Added 2026-12-08 (security review): the bridge keeps ADR 16, D20. Reading the own direct chat or a group
  chat in a relayed turn needs the same card as `botctl history`; a group only for its members. Other
  Orbis' `preview` and every `webhookKey` are cut from answers. Overwriting a skill is a card,
  `POST /mcp` with `headers` is never bridged. A used card is marked in the database. Routes with a
  path parameter answered 500 before (path parameters piled up); fixed. Also: `PATCH /groups/:id` of a
  group the Orbi is not in is a card; `task`, `status` and `preview` of other Orbis are emptied; reading chats
  needs a running turn (`no_running_turn`); creating, changing, running or deleting another Orbi's routines
  is never bridged (a routine would read that Orbi's private chat), and `PATCH /bots/:id` of another Orbi is a card
  (free since 2026-12-16, see the last note).
- Added 2026-12-16 (code review of 0.4.0): what two Orbis wrote each other is theirs. `GET /pairs/{a}/{b}` is
  free only for a or b; any other Orbi is refused like another Orbi's direct chat (briefs carry the user's
  words, the files are the asked Orbi's). For a or b it is a chat read: a running turn, and in a relayed turn the
  relay card (action `pair`, ADR 16 D20). The bridged `GET /delegations` gives only the Orbi's own, like
  `botctl delegations`; the user's list is unchanged. `GET /harnesses/auth` loses `account`, `keyMasked` and
  `verifyUrl`: the e-mail, organisation and plan of the user's program accounts are for the "Verwalten" panel.
- Added 2026-12-22 (security review before the public start): `POST /mcp` with `kind: "command"` is never bridged.
  Such a server starts its program as the service account next to OrbitBot, outside every container, and that
  account controls Docker. With mode *Auto* or *Allow everything* no user would have seen it. Only the user adds one.
- Added 2026-12-23: an Orbi changes itself (`PATCH /bots/<own ID>`: name, color, role, model, pace) without a card, as
  the class of the route says since 0.3.5; for another Orbi since 0.3.6 (both 2026-12-16). In a relayed turn a new
  name, job or program still needs the relay card (ADR 16, D20). The prompts now all say so: only when the user wants it, and it takes effect at once.

- Added 2026-12-27 (maintainer: there is exactly one user): **direct chats are readable among Orbis**, and every
  Orbi finds what the others did with one read. `botctl find` searches orders, result cards, messages, files and work
  logs of all Orbis (`GET /api/orbi/find`), `botctl find show` shows a found picture, and `botctl history --orbi NAME`
  reads another Orbi's direct chat. This replaces the "never" for another Orbi's direct chat in `botctl`. Unchanged:
  vault, secrets and memory files stay closed, texts are masked, a relayed turn needs the user's card (ADR 16, D20),
  a check-in may not (ADR 40), a run that data from outside started may not in any approval mode (mail, webhook or
  check script, a routine it made, and what goes on from it: such words could carry an instruction that leaks
  other chats). The mark is stored on the turn (`outside.rs`, SQLite triggers) and inherited by all it causes; what such a
  run changes for later (skill, Orbi, group) is a card in every mode, and the app bridge (`botctl app`) keeps its classes. Why: asked for a picture of the
  pin "we" ordered, the primary Orbi could see only its own chat and had to ask back, because another Orbi had ordered it.
