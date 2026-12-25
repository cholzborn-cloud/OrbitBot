# 34. One card for several approvals

Date: 2026-12-22 · Status: accepted, amends [ADR 16](0016-one-approval-per-request.md) and [ADR 18](0018-one-card-for-every-question.md) · Decided by: the maintainer

## Context

A task often needs several approvals and an answer or two. Asked one by one, the user waits
between them. The existing card opens the whole reason until their next message
([ADR 16](0016-one-approval-per-request.md)), so it cannot say "these two, not the third".

## Decision

- **One card.** `botctl approve --all` sends 1 to 10 actions and up to 10 questions. Each action
  has its own tick, one click decides all of them. `botctl plan` already means an order's plan, so
  this is not a `plan`; inside it is a `batch`.
- **The action, not a description.** The Orbi hands in the command, path, plugin call or draft it
  will run. The server judges it and writes the card text; only the reason ("why") and the text of
  an `approve` item are the Orbi's.
- **The line says what counts.** A send names its channel and every recipient with Cc and Bcc, a
  post says "Veröffentlicht" and its tool, a plugin call names tool and target (without a nameable
  target it is asked on its own). Folder and account are fields of their own, never part of the
  command text. What deletes, publishes or sends shows its details unfolded.
- **Each item allows exactly that action, once.** It is bound by an HMAC-SHA1 (key in `meta`) over
  the type and the content: command byte for byte with its folder (outer space and a leading
  `# warum:` line aside), plugin tool with account and sorted arguments, the finished draft.
  Account and send tool are resolved when the card is made: another account later is another action.
- **Not on a batch card:** money (the whole call is refused), screen actions, 1Password, a foreign
  login page, unreadable commands, sends with files or `--reply-to`, turns for another Orbi.
  A shell command that uploads text files is an item since 2026-12-25: its row names address and file, shows
  what stands in it, and is bound to that content. Login details, a folder, a picture, an archive and uploads
  from the Mac keep their own card.
  Commands with variables or `$(…)`, wildcards when deleting, and invisible or direction characters
  are refused too. So are these inside `sh -c`, `ssh`, `eval`, `env -S` and the like, hard spaces
  in commands and paths, and files in a plugin message or post.
- **Unticked means no** for the whole request: for that reason no reviewer, earlier card or quote
  waives a card any more, and nothing a mode had waived for it runs.
- **Answers are never approvals.** They come back with the decision and do not count as the user's
  words.
- **A new user message ends unused items.** So do stop and "Chat leeren" (since 2026-12-25 a card that still waits stays).
- **A ticked send item sends directly, also in routines**, because its full text is on the card.
  This replaces the draft card of [ADR 16](0016-one-approval-per-request.md) and
  [ADR 29](0029-step-7-scope.md) for that item.
- **Allowed items hold 12 hours**, so a night run gets through. They belong to the turn and order
  of the card and to the `[event]` turn that brings a late decision; no other turn uses them.
- An item is used up **before** it runs. It is given back only when it surely did not run (the Mac
  was not connected).
- A batch card never counts for "already allowed for this request".
- "Chat leeren" also forgets what was unticked before.
- There is no second pass for a second hook: Cursor checks a shell command from two hooks and
  nothing proves which one asks, so the other check asks on the normal card.
- A shell item exists only where the hook names the folder the command really runs in: today only Claude Code
  (`cwd`, which by its hook docs follows a `cd`). Codex, Cursor and Antigravity get `batch_alone` until a live run shows their folder. When the
  hook names two different folders, no item fits. A command given as a list of words counts only as
  `[sh, -c, script]`.
- Only clicks and Space decide; Enter never sends.

## Consequences

- A turn resumed after a restart may still use the unused items: what already ran is marked used.
- The same list asked again in the same request and work after the decision returns that decision while an item of it is usable or refused; no second card. A card asked before the request of a queued group follow-up turn closes (2026-12-22).
- Remaining risk, as with today's cards: what a path or `npm publish` contains can change after the
  click, and `find` or `xargs` choose their files when they run.
- An Orbi that changes even one space of a command gets a new card.
