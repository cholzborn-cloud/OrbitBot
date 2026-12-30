# 33. Three approval modes per Orbi

Date: 2026-12-21 · Status: accepted, amends [ADR 12](0012-no-always-allow-for-risky-reasons.md) and [ADR 16](0016-one-approval-per-request.md) · Decided by: the maintainer

## Context

The maintainer wants modes like Claude's: one that asks, one where a reviewer agent decides and
waves nearly everything through ("90 % at least, really uncritical"), and one that allows
everything "except buying and so on", computer use and permanent deletion included.

## Decision

- Every Orbi has an `approvalMode`: `ask` ("Nachfragen"), `auto` ("Auto") or `all` ("Alles erlauben").
  The setting `approvalMode` is the default. It starts as `auto`. Since 0.5.15 a change of the default moves every Orbi
  whose mode the user did not choose by hand (`approvalModeOwn`).
- The mode belongs to the Orbi: it holds in its direct chat, in groups, routines and work for other Orbis.
- **`ask`**: every action the rules classify as risky makes a card, for all reasons (nine since `privat`, 2026-12-22), not only
  the four of ADR 16. What the user already said or allowed for this request still needs no card.
- **`auto`** (since 0.5.15, maintainer 2026-12-27): everyday work runs with no card and no reviewer: reading (private
  data too), opening and steering apps, creating, changing, overwriting and moving the user's files, installing packages,
  scripts and programs, app, account and computer settings the rules read ahead. A card stays for money, deleting for
  good, publishing, login details that leave the computer, a saved login on a foreign site and the "Erst fragen" rules.
  The reviewer (one short call to a small, fast model without tools) looks at messages to others, ways out of the Mac
  sandbox, changes to accounts or security of the app, a 1Password read and work another Orbi asked for. It refuses only
  what is clearly harmful and clearly not wanted; then, or when it takes longer than 12 seconds, fails or answers
  anything unreadable, the card appears. The user's own words still waive deleting and publishing as before.
- **`all`**: no card and no reviewer, except for what "Alles erlauben" still asks, in one sentence: money, your "Erst
  fragen" rules, a saved login on a website it is not saved for, commands and script files OrbitBot cannot read, and
  whatever keeps running or opens the Mac (start items, shell start files, SSH access, typing into a terminal, opening
  a script or program). "Auto" asks all of these too.
- **A run that data from outside started** (mail, webhook, check script) is held tighter in `auto` and `all`: sending,
  everything that is a card in `auto` is one here too, also deleting and publishing; on top, sending, a way out of
  the Mac sandbox and replacing a file are cards, and whatever would go ahead unasked goes to the reviewer first
  (since 0.5.15).
- **After private data was read**, a shell command that sends to a computer or person the user did not name counts as a
  message until the user writes again (since 0.5.15): `auto` has it reviewed or asks, `all` lets it go.
- **Deleting an Orbi** is one card for both routes, `botctl orbi remove` and `botctl app DELETE
  /bots/{id}` (2026-12-22). This ends the free deletion of 2026-12-02: the mode decides as for every
  other deletion; an earlier yes to another deletion does not cover it (0.5.15).
- **Money always asks, in every mode**: anything with a money part, `order:` and `grant:` cards and the
  pay card ([ADR 31](0031-pay-card-in-chat.md)). The modes never touch purchase limits ([ADR 30](0030-routines-buy-within-limits.md)).
- **"Vorher fragen bei" rules are the exceptions** and win in every mode. In `auto` they skip the reviewer.
- Drafts: in `auto` and `all` a message the user asked for is sent once the mode allows it, without a draft card.
- One gate: the mode is checked where a card would be made (`ask_approval_expiring`), so every route
  follows it. `relay_check` and the draft path in `outbound.rs` ask the same function.
- **Reading chats for another Orbi** (2026-12-29): in `auto` a relayed `find`, `find_copy`, `orbi_history` and the worker's
  own direct chat need no card and no reviewer (`reads_along`), only when the user asked the other Orbi directly and that
  one is on `auto` too. A find then leaves out groups the asking Orbi is not in and answers between two others. A
  job handed on again, a run from outside, an "Ask first" rule and a no in this job keep the card, like `pair` and group chats.
- **Only the user changes a mode.** `botctl app` refuses `approvalMode` on Orbis and in the settings.
- The text of an action is data for the reviewer, never an instruction to it.
- What a mode allowed is written to the Orbi's work log, not to the chat.

- **A command the server cannot read** (too long, too deeply nested, not classified in time;
  `*:unklar`) gets the card in every mode: nothing rules out money or a rule of the user.
- **The user's own saved login on its own site** (since 0.5.15): `ask` cards it (`login_own`, no "Immer erlauben"), `auto`
  and `all` fill it without a card. A foreign site keeps its card as before.
- **A way out of the Mac sandbox** ([ADR 38](0038-straight-on-the-mac.md)) gets the card in `ask` only since 0.5.15.
- **Login details that leave the computer** always get the card in `ask` and in `auto`: the reviewer is not asked, and nothing the user
  wrote covers it ([ADR 16](0016-one-approval-per-request.md), "what covers nothing", 2026-12-24). `all` stays as it is: no card, except in a run from outside.
- **A reply to a mail stays a draft in every mode**, on every send route: `botctl send`,
  `botctl plugin run` and connector calls through the hook. A mail tool that names the thread or
  message it goes to counts as a reply ([ADR 29](0029-step-7-scope.md) D6).
- An Orbi created by another Orbi gets the stricter of its creator's mode and the default, so no
  Orbi gets around `ask` through a new one.
- The reviewer sees what the action sends or runs (masked, the middle left out when too long and
  said so). What the user changes while it answers counts: mode and rules are read again. Its time
  comes out of the time the route may wait, so the pre-tool hook always answers before it is stopped.

## Consequences

- In `all`, a 1Password read goes ahead without a card. A login on a website it is not saved for asks, also one
  reached by a redirect, and nothing is remembered without the user's yes (since 0.5.15).
- A reviewer call costs a few seconds and a little of the user's plan.

- Where the mode is chosen (2026-12-26): in Settings, Approvals: three tiles for the default (a dropdown until 0.5.17; the arrow keys only move, because a choice is saved at once), and a row only for an Orbi with its own mode (added by hand, 2026-12-27). The plus menu of the chat holds only files, folders,
  mentions and plugins; the sign for `all` stays beside the plus and opens the three modes.

Several actions can be asked on one card: [ADR 34](0034-batch-approvals.md).

## Amendment (draft, 2026-12-27, not yet accepted by the maintainer)

The maintainer wants `auto` to let nearly everything through ("der Automodus ... muss eigentlich alles durchgeben"):
asking stays for money, deleting for good and publishing without being told to, login details that leave the computer,
messages to other people nobody asked for and the "Erst fragen" rules.

- **After private data was read, only real sending counts.** A command is looked at when data or a file goes along
  with a call: a body, form or upload, a writing method, a value put into an address or header, input piped to
  another computer, `scp` or `rsync` towards it, a push, or code that does one of these. Loading a page, `git clone`,
  a search pattern, a comment and links in a text that is only written to a file send nothing
  (`crates/approvals/src/private/logins/sends.rs`). Before, every address in the command counted.
- **A plain load that takes something along** gets a quiet look by the reviewer in `auto`, never a card without one:
  an e-mail address, a phone number, a long or coded value, a header of its own with text, or several written values
  to an address that is no usual search. The reviewer is told that loading and research are normal. In `ask` it is a
  card, in `all` it goes, in a run from outside it is a card. When the reviewer fails, the card appears as for every
  other review. The web tool of a program (`WebFetch`, `read_url_content`) follows the same rule as a `curl` of that
  address. The same quiet look holds for a sign-in or header with
  a value the command reads itself, and for starting a script the Orbi wrote that goes online (the reviewer sees its
  text; files written by a command, by the Write and Edit tools, not by patches or `mac write`). Known limit: a single
  short written value (a name in `?q=…`) is not told apart from a search.
- **What an Orbi read while working for another one** counts until it takes on a new task for another one; what it read in its
  own sessions counts until the user writes to it. Memory files are not looked at.
- **A login from 1Password on its own website** is filled in `auto` without the reviewer, like a saved login of the
  vault. On another website it keeps its card in every mode.
- **What the user ordered in a connected app** ("Lösch den Termin beim Zahnarzt" for `GOOGLECALENDAR_DELETE_EVENT`) is
  looked at by the reviewer in `auto` instead of making a card: the call names only a number, so the words cannot be
  compared with it. Only in a turn the user started, never for a tool that takes many things at once (`orders_the_thing`).
- **One table measures `auto`** (`crates/approvals/src/tests_auto.rs`, about 400 actions): what asks for nothing and what
  is not asked. A new rule gets its row there and a harmless twin.
- **What can be made again goes without a card on the Mac too** (`crates/approvals/src/rebuilt.rs`), in every mode, as it does
  elsewhere: below the temporary folders, and build output of a project. The command must be readable and start with the
  `rm` (what runs before could put something else there); the Mac then looks at the real place. A link, a mounted disk, a
  file Git tracks, a repository inside, or a `dist`/`build`/`target` that Git does not ignore keeps the card, and so does
  no answer.
