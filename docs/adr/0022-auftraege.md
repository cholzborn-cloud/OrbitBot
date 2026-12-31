# 22. Aufträge: long work with a plan, a card and a finish

Date: 2026-12-07 · Status: accepted · Decided by: the maintainer (strong long work in chats; no
sidebar entry and no "Braucht dich" strip) and the night plan of step 6 (the rest, with the defaults
below, because the maintainer could not be asked)

## Context

Long work in chats got lost: steps were forgotten, an Orbi stopped early and said "done", a
handoff vanished, the Mac was missing and the user had to say "weiter". The
step 6 plan designed an Auftrag (mission) and built it in
phases 0 to 3. The night of 2026-12-07 cut it down and finished it. This ADR records what exists,
what was cut and why, and the defaults.

## Decision

**What exists (the core).**

- An Auftrag is a stored goal with steps, a state machine, an append-only event log and a done gate
  (`crates/server/src/mission/`). The Orbi uses `botctl plan`, `step` and `finish`; `finish` is
  refused while a step or its proof is open. A plain `botctl ask` makes a minimal Auftrag for
  bookkeeping only.
- A delegation can belong to a step and carries a fixed answer format
  ([ADR 14](0014-durable-delegations.md)).
- **Superseded by [ADR 23](0023-chat-as-messages.md):** the live, compact and report cards below are gone from the
  chat; the data and the `mission` event stay.
- One live card per Auftrag in the chat (steps, owner, proof, elapsed time, handoff lanes), one
  compact card for a plain handoff, and a short report after the owner's closing words. The Mac app
  turns a change into a notification.
- (Until 2026-12-18, see [ADR 23](0023-chat-as-messages.md)) A typed status question ("Stand?") is answered by the server, with no model turn
  ([ADR 16](0016-one-approval-per-request.md), [ADR 20](0020-group-conversations.md)).
- `waiting_user` and `paused_limit` follow the real wait by one reconcile.
- Nothing here waives an approval card: not a plan, a step, a reminder or a wake-up.

**Removed on the maintainer's word (2026-12-07).** The "Braucht dich" strip above the composer and
the "Aufträge" row in the sidebar ("das will ich nicht"). With the overview gone, `GET /api/missions`
needs `chat`.

**Added to finish the work (night of 2026-12-07).**

- **Finish reminder.** After a turn that ends with an open own plan in the direct chat, while the
  Orbi waits for nothing (no open delegation, no open question card since the plan began, the next
  open step is not the user's, no queued turn that looks at this plan again), the server queues one
  `[Auftrag offen]` event that says what is missing, also when only `botctl finish` is missing. Not
  after an `[agent]` turn for another Orbi and not after a status question. At most 2 per Auftrag, the second only after step progress. In a group, the owner of the
  open planned mission gets a `finish` turn under the same cap, also not while the next open step is
  the user's ([ADR 20](0020-group-conversations.md)).
  The counter lives in memory.
- **Proof files.** `botctl step done --file|--screenshot` checks that the path exists, is a file and
  is not empty; otherwise it fails and the step stays open. It runs in `botctl` before the API call.
- **Mac wait.** If `need_mac` fails in a turn for the user, the server remembers the Orbi, the
  Auftrag becomes `waiting_mac`, and a watcher wakes the Orbi once with an event when the Mac is
  connected ([ADR 9](0009-orbi-controls-the-mac.md)). Not after newer words of the user, not after a day
  (6 hours before 0.5.12). A plan with no change for 12 hours is cancelled, but never while it waits
  for the Mac.
- **Mac UI lock.** One Orbi at a time drives `mac ui` tool calls; the lease ends 60 seconds after
  its last call. Others get `409 mac_busy`. `describe`, `run`, `pull` and `push` are free.
- **One card per draft.** A new draft of the same Orbi to the same recipients with the same subject,
  channel and delivery tool replaces an older, unedited, unsent draft card (`replaced`, hidden,
  sending answers `409`).
- **Prompts.** Plan first in `aufgaben.md`, a check step with proof as the last step, no server
  internals in `uebergaben.md`, plan and `@Name` steps in `gruppenchat.md`, the wake-up sentence in
  `CORE.md`, and a screenshot line for Mac UI steps in `computer.md`.

**Cut or dropped (each with its reason).**

| What | Why |
| --- | --- |
| "Stand?" button and `GET /api/missions/:id/status` | The card shows the steps and the time. A typed question still works. |
| Overview without `chat` | Its only user was the sidebar. |
| `result` on the report card; an empty report card; "Auftrag gestoppt" for plain asks | The closing bubble sits right above the card. A plain ask was never an Auftrag to the user. |
| Repeat detector | It needs a mission, but the failing chat had none, and phase 0 fixed its cause. It was dead code. |
| Handoff receipt (`--for-user`, 3b F1) | The lane already shows who works and for how long. |
| `ask --direct` (3b F2) | It changes the exactly-once delivery of ADR 14 for little gain. |
| Typing skips the question card (3b F3) | An open card harms nothing, and the change collides with the Mac work. |
| Quiet state lines (3b F4), choice cards (3b F6) | More UI the maintainer does not want; question cards already offer options. |
| LLM judge for the finish check | A plan has at least one step, and plain asks are closed by the server, so it could not run. |
| Check step as a server default | One prompt line replaces it. |
| Lead decides first, fan-in, 2 members at once, review limits | `@Name` already wakes members; they can already move steps. They would change ADR 14 and ADR 20. |
| Retry limit of 3 per step | Loops happen inside a turn. CORE rule 4 covers them; `attempts` is still counted. |
| Twelve-job before/after benchmark | The old build is not available as a test instance. A live test with 8 scenarios replaces it. |

## Defaults chosen without the maintainer

At most 2 finish reminders, a 6-hour Mac wait, a 60-second lease, the slim report card, and one card
per draft. Change them if you disagree.

## Consequences

- A reminder is one more turn, at most two per Auftrag. A restart allows two more.
- Mac waiters survive a restart (since 0.5.9). A wake can
  come up to a day after the miss. A crashed holder blocks `mac ui` for others for up to 60 seconds.
- `botctl` refuses Mac paths for proofs; the error points to `mac pull` or `--command`.
- Every cut is code-only: stored values stay readable, no migration, no dropped column.
- Commits stay local until the maintainer allows a push and a deploy.
