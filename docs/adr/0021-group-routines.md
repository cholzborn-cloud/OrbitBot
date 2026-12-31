# 21. Routines for a group

Date: 2026-12-03 · Status: accepted · Decided by: the maintainer (groups optimised for perfect workflows)

## Context

A routine could only start a turn in the direct chat of its Orbi. Work a team does regularly needed
the user to write in the group each time.

## Decision

- A routine has a target ("Ziel"): its Orbi's own chat, as before, or a group the Orbi belongs to.
  Only the user can set it; `botctl routine` is unchanged.
- A run for a group (schedule, once, catch-up, webhook, "Jetzt ausführen") starts a discussion as in
  [ADR 20](0020-group-conversations.md). All members answer, whatever `@` names the instruction or
  the webhook data hold, and the routine's Orbi is the lead.
- **It is background work, never the user's words.** A group turn counts as the user's only if the
  message its discussion answers is the user's (`turn_origin`); otherwise its origin is `routine`.
  So no words, no allowed card and no "always allow" rule for sending waive a card, sending makes a
  draft, and cards have origin `background` and expire (superseded 2026-12-10: only money cards
  expire, see [Architecture: Approvals](../architecture.md#approvals)). These turns carry no text, and they do not
  start or end a request of the user ([ADR 16](0016-one-approval-per-request.md)).
- The group message has the routine's name in `routine` and no `sender`. It ends no discussion the
  user started. A message of the user ends a routine's discussion, as in ADR 20.
- Webhook data stays in `<untrusted_data_webhook>`, and every prompt of the discussion says that a
  routine started it and that this is no approval.
- **A working group refuses the run**; nothing is queued. "Working" means any turn of the group is
  unfinished, except those of members the user paused, so two discussions never mix. Manual runs and webhooks get
  `409 group_working`. A scheduled or catch-up run is recorded as `busy` and left out. A one-time
  routine stays due and starts when the group is free; after 90 seconds its catch-up rule applies.
- `routine_runs` gets its status when the first round is done: `error` if a member failed, `stopped`
  if the discussion was stopped. A paused member does not hold it up.
- If the group is deleted or the Orbi leaves it, the routine runs in the direct chat again. Its card
  no longer names the group, and coming back to the group does not aim it there again.

## Consequences

- One run costs at least one turn per member, like a plain group message.
- Changed 2026-12-29 (before: one paused member with an unfinished turn blocked every routine of the group): members
  the user paused take no part in a routine's run and make up for nothing. The first of the others leads. Paused in the
  middle, a member leaves the run. When all are paused, the run is `skipped` and the history says why. What the user
  asked a paused Orbi waits for it as before and holds up no routine; so does the answer to its question card, also in a
  routine's run. A check script looks on the computer of the
  routine's Orbi: while that one is paused, the run is `skipped`, too. A takeover, a payment and a usage limit are no
  pause of the user: that Orbi goes on by itself, so the run waits for it.
