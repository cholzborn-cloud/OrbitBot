# 50. Long sessions are summed up quietly, and an Orbi looks up the rest

Date: 2026-12-30 · Status: draft (waits for the maintainer) · Builds on [ADR 24](0024-orbis-use-the-app.md) and
[ADR 41](0041-memory-upkeep.md)

## Context

Claude Code goes on in one session for weeks. Chats grew to 810,000 tokens, all of it read again with every call. That
costs, and an Orbi gets worse at its work in a very long session. Claude Code's own summary comes in the middle of an
answer, and the user waits for it. The maintainer: no answer may take longer, nobody sees it, an Orbi sums up but does not
carry everything along, and it can look up the rest at any time.

## Decision

- **After the answer, in the background** (`compaction.rs`). When the Orbi has nothing left to do, the server runs `/compact` in
  the same session with the same model. It is no run of the Orbi: no line, no event, no message, no unread mark. A failure
  is only in the server log. The usage has a row of its own (`status: "compact"`): its cost counts, but it is no task.
- **Size** is what the last single call read and wrote, kept for each session: direct chat, group, routine, work for others.

  | When | From | Why |
  |---|---|---|
  | The user began a new topic | 50,000 tokens | A new session holds about 40,000 already |
  | The same topic goes on | 120,000 | Before the model gets slow and forgetful |
  | In both cases | 20,000 more than after the start or the last summary | One must not follow the other |
  | In the middle of a run (Claude Code itself) | setting 300,000 | Brake for one very long run. It fires from 267,000 on; only a single step of more than 33,000 tokens gets past 300,000 |

- **The Orbi names the new topic** with `--new-topic` at `botctl say` or `botctl show`. No extra model call. Without it, or with
  an older `botctl`, only the second row counts.
- **A message ends the summary at once**, and its turn starts only when the summary is over, so there are never two on one session.
  Cut off, the session stays as it was (*measured* with 2.1.347 at 15 moments, SIGTERM and SIGKILL). From 200,000 tokens on the turn
  waits for it, 90 seconds at most: otherwise somebody who writes quickly ends up at the brake. A further message in that
  time does not end it either: it comes after the summary, together with the one before it.
- **It waits** for 15 seconds of quiet, after a cut 60, then 180. It never runs while the Orbi is paused, at a limit or signed
  out, or when less than 10 % of a limit is left. One at a time on a server, beside "Working at once", four minutes at most.
- **What lasts goes into the Orbi's brain**, not into its context. The summary ends with a list "Merkzettel". The server puts each entry
  into the work log with the day of the message it comes from. `botctl history --search` finds these notes, every message, every
  card with its order and prices, and both memory files: slips and other forms of a word count, newest first, at most 6,000
  characters. The prompt has one fixed line that says so. Nothing from there is added to a turn.
- **Notes in the prompt are cut, too**: the first 8 KB of `MEMORY.md` and `USER.md` (32 KB before), without the work log.
- **A module goes into a session once** (`session_modules.rs`). The shopping module went in 22 times in one chat (*measured*). The next
  message only names it, with its file; the line on how to fulfil the wish, the safety rules and the approval mode stay in
  every turn. It goes in whole again after every summary, also Claude Code's own, in another session, after a run that
  did not end well and when its text changed. Only for programs that tell of their summaries.
- **"Vergiss das"**: `botctl history forget` takes messages and notes out of every search of every Orbi, and the session is summed
  up again, with the order to leave them out. In a group the message also leaves the history in the next prompts, and the notes
  of every member about it go. The server keeps them out of the notes; the summary itself is up to the model. The user still sees the message; clearing the chat deletes it.

## Consequences

- An Orbi that does not search does not know. The line in its prompt is all that makes it.
- Until the session file is deleted (clearing the chat), it still holds what was forgotten. No Orbi is told to read it.
- Other programs sum up by themselves or not at all; nothing changes for them.
- A quick talk pays for summaries that are cut off: each has read the session from the cache.

A session that begins a run above 250,000 tokens, or whose size is not known (from before 0.5.16), runs
without the brake of Claude Code: otherwise the first message after the update waited for the summary
(58 seconds with 810,000 tokens). It answers first and is summed up afterwards.

## Note 2026-12-30: a quick talk

The wait before a summary (15, 60, then 180 seconds) let a session from before 0.5.16 grow from 274,000 to 430,000
tokens in 18 minutes: the next message always came first. From 200,000 on the summary begins at once, and the next
message waits for it, at most 90 seconds instead of 45. One took 47 seconds.
