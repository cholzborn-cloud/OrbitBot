# 14. Durable delegations between Orbis

Date: 2026-11-30 · Status: accepted · Decided by: the maintainer (plan "harte Übergaben", 2026-11-30)

## Context

The maintainer said handoffs between Orbis are shaky and slow, above all in long coding tasks
with a lot of back and forth. `botctl ask` was an in-memory oneshot with a fixed nine-minute wait:

- a stop, deletion or restart of the asked Orbi lost the promised late answer;
- a cut-off `botctl` could lose the answer while the asker waited for its slot without a limit;
- A asking B while B asked A blocked both for the full nine minutes, and the lent slot went to
  any waiting Orbi instead of B;
- silence ("(Keine Antwort.)") and error bubbles woke the asker as if they were answers;
- late answers from a group landed in the direct chat, `say` in an `[agent]` turn wrote into the
  asked Orbi's chat with the user;
- nothing limited chains or ping-pong, the prompt described tools that do not exist, and a usage
  limit looked like an error or even like the end of the context window.

## Decision

- A delegation is a row in SQLite (`delegations`), not a waiting future. It ends exactly once:
  `answered`, `failed`, `cancelled` or `expired`. All state changes go through one atomic
  `UPDATE … WHERE status IN (…)`; delivery to the asker is a second atomic claim
  (`delivered_at`) in the same transaction as the asker's `[task done]` turn.
- `botctl ask` waits only while the asked Orbi is free, at most `ASK_WAIT_SECS` (default 90 s,
  capped at 110 s). That is under the only shell limit of the four programs that kills a
  command (Claude Code, 120 s); Codex (unified exec), Cursor and Antigravity move a long command
  to the background after 10–30 s and keep it running, so a 90 s wait never kills `botctl` there.
  A busy Orbi, a loop in the chain or a longer job returns "Läuft als Übergabe #N" at once.
- The same `botctl ask` in the same turn (turn id and SHA-1 of the brief) finds the same
  delegation, so a retry after a killed `botctl` never starts a second turn and gets the answer.
- A reworded retry of the same job (2026-12-01): while the asked Orbi still works on an open
  delegation from the same asker in the same task (same root), another `botctl ask` to it joins
  that delegation instead of starting a second one, and the message says so with the original
  brief. A joined ask returns at once and never waits: the first ask keeps its wait and lent slot,
  and the answer arrives once. Root, lookup and insert share one transaction, so two asks at the
  same time never both start a delegation. `botctl ask --new` starts a separate delegation for a
  genuinely different job. Text similarity was rejected: it is unreliable on German rewording.
- The waiting asker keeps its slot and lends it to exactly the asked Orbi's turn, which skips the
  run queue's semaphore. Approval and handoff waits still lend a semaphore slot, and taking it back
  waits at most 10 s.
- Lifecycle: stop, deletion or pause of the asked Orbi ends its open delegations and tells each
  asker; stopping the asker cancels everything below it (by `parent_id`) without waking anybody
  and stops only the turns that work on those delegations. After a restart a queued delegation
  runs, a running one continues from the task note or fails with a message, and every finished
  but undelivered answer is delivered. Time in which nobody could answer does not count: a start
  gives every open delegation the full deadline again, and a computer that slept moves it by the
  time it slept. A 15-second sweep expires delegations after
  `DELEGATION_DEADLINE_MINUTES` (default 24 h) unless the asked Orbi is working on them, and
  delivers anything nobody picked up.
- Delivery: a silent answer closes without a turn; a failure arrives as a failure with its reason;
  a late answer runs in the chat the question came from (a group, too); `say` in an `[agent]` turn
  becomes the answer. While the asker is still in the turn that asked, the answer waits for that
  turn's end (or for `botctl ask --status`), so it is never both read and delivered.
- Limits: a chain is at most 4 Orbis deep, and two Orbis ask each other at most 6 times per root
  task (all asks of one turn share a root; a `[task done]` turn stays in its root). The server
  refuses more with `409 delegation_limit`; the prompt says the same.
- Usage and rate limits of a provider are `AgentEvent::Limit { retry_at }`, not errors. The Orbi
  waits until then (else 15, 30, 60 minutes), shows one calm line, continues from its task note,
  and its open delegations stay open: their deadline moves to the end of the limit plus
  `DELEGATION_DEADLINE_MINUTES`, in the database, and a new ask to a held Orbi counts from there; their
  askers are told once. A weekly limit names its day ("resets Dec 4, 3pm", "resets Thu 10am",
  "try again at 9:30 AM on 5 Dec"); the Orbi waits until that day, not just the next morning.
- Login copies (2026-12-01): the login home (`DATA_DIR/auth/<program>/home`) is the one source of a
  program's login. Before and after every run every older copy (Orbis, the service account) gets
  it; a copy newer than the source (its Orbi renewed it) is never overwritten. Copies are never
  taken back from Orbi homes: an Orbi writes its home freely, and no file there proves which account
  it belongs to, so taking one back would let one Orbi sign all others into another account.
  Files in Orbi homes are read and written folder by folder with `openat`/`O_NOFOLLOW` and replaced
  by a rename. Sign-in, sign-out and these copies share one lock; a sign-in a sign-out overtook
  copies nothing, and after a sign-out nothing is copied until the next sign-in. The server renews
  the Claude Code and Codex logins itself ([ADR 17](0017-server-renews-logins.md)).

- Long tasks: the Orbi's task note is not cleared while delegations it started are open. A
  delegation has its own note (`delegation_notes`), so `botctl task note` in an `[agent]` turn
  never touches the asked Orbi's own task, and the continuation after a context end, pause, limit
  or restart uses the note that belongs to the delegation. `[agent]` turns run in a separate
  harness session per Orbi (`peer_session_id`), so delegated work does not grow the context of the
  Orbi's own task; resetting the session (wipe, program change) resets both.

## Addendum (2026-12-22, chains, corrections, stop)

- An asked Orbi that asks on and ends its turn keeps its delegation open while a child is open,
  its answer is not delivered or the `[task done]` turn for it has not run. Its waiting
  `botctl ask` hears "Läuft als Übergabe" at once, so a loop back to the asker never blocks. That
  `[task done]` turn serves the delegation again: it runs in the delegation session, gets the
  brief, and what it says is the answer. A silent child wakes the waiting Orbi too. Neither the
  sweep nor `recover` ends a delegation that waits for a child.
- A join no longer needs the same root when the turn is the user's (their message or the
  continuation of their order): without a root it joins the newest open delegation to the same
  Orbi without a parent from the same chat (same planned step). `--new` still starts another.
- A stop of the asker also claims finished answers that were not handed over, so nothing wakes
  after it.

## Consequences

- `POST /api/orbi/ask` returns a JSON `Delegation` with `message` instead of plain text; new
  routes `GET /api/orbi/delegations[/:id]` and `GET /api/delegations`; `botctl ask --status N`
  and `botctl delegations`.
- A stop of the asker drops its queued `[task done]` turns like any other queued turn; that is
  the stop's meaning, not a lost answer.
- After a restart the limit hold is gone; a still-limited provider simply reports the limit again.
  The pushed deadlines stay, so no delegation expires meanwhile.
- If an asker stops waiting while the lent turn runs, two harness processes share one slot until
  that turn ends.
- Added 2026-12-03: with one sandbox per Orbi, files and folders below `/orbitbot/workspace`, `/orbitbot/attachments` and `/tmp` that a brief or an answer names are copied into the other Orbi's `attachments` folder (at most 10, 25 MB each; a folder as `.tar.gz`), and the text lists the new paths. Files the asked Orbi showed with `say --file` are copied, too. On local and SSH computers the Orbis share the disk, so nothing is copied.

## Addendum (2026-12-06, step 6 phase 2)

A delegation can be tied to a step of a mission (see the step 6 plan):
with `botctl ask --step N`, or automatically to the only open step owned by the asked Orbi, or (without a plan) to
step 1 of a minimal mission. The link is set before the asked turn starts. For a plan step the
idempotency key contains the step, and a reworded `ask` joins only an open delegation of the same
step; two asks for the same step at the same time share one delegation because the root, the
lookup and the insert run in one transaction, and asks for different steps never join. For a plan
step the server appends a fixed answer format (`Status`, `Ergebnis`, `Belege`, `Was fehlt`) to the
brief. At every end of the delegation it reads the answer exactly once and writes the result into
the step. In a plan, only `Status: fertig` closes the step, free text counts as partial, and
nothing is asked again automatically.

One deviation from the quiet-answer rule above: a silent answer to a step-bound delegation wakes
the asker once, with a note from the server, and blocks the step. Without it the mission would
hang unnoticed until phase 3 shows the card. Fan-in stays out: delivery is still one answer per
delegation.

A plain `ask` (no plan) is tied quietly to step 1 of a minimal mission for bookkeeping only: its
text, idempotency key, join, delivery text and silent-answer rule stay exactly as above, and any
non-empty answer ends that step unless the answer itself says it is partial or blocked. The answer
format, the step key, the step line and the wake on a silent answer apply only to steps of a
mission with a plan.

## Addendum (2026-12-07, night plan of step 6)

The handoff receipt (`--for-user`) and `ask --direct` of the step 6 plan were dropped, and fan-in stays
out. Delivery is still exactly one answer per delegation. The lane on the card shows who works on a
step and for how long. See [ADR 22](0022-auftraege.md).

## Addendum (2026-12-07, chat as messages)

`botctl ask --say "<one sentence for the user>"` stores one sentence (at most 200 characters, secrets
masked) in `delegations.say`. It is no part of the idempotency key. The user's handoff line shows it;
without it the server uses the first sentence of the cleaned brief. The user sees the brief and the
reply only after cleaning in Rust (no frame, no file list). See [ADR 23](0023-chat-as-messages.md).

## Addendum (2026-12-07, slice 2: join notes)

A joined ask used to throw its new text away, so the working Orbi never heard a correction. Now a joined
ask stores its masked text as a note (`delegation_corrections`, unique per delegation and SHA-1 of the text).
The note is delivered exactly once to the working Orbi, at its next tool call, framed "Nachtrag von X
(keine Freigabe)", or in front of the peer prompt if the turn is still queued. The delegation key, the
status and the one-answer-per-delegation rule do not change. The handoff line shows the note as
"Korrektur an X weitergegeben"; no extra bubble is sent.

## Addendum (2026-12-29: nothing sent is lost on the way)

A note brings the files it names, like a brief: the list of the copies is stored behind its text and only
the working Orbi reads it. If the job ends while they are copied, the ask becomes a delegation of its own.
What `botctl say` sent in a turn that a usage limit or a takeover of the screen cut off is kept with its
files and stands in front of the answer of the turn that goes on.
