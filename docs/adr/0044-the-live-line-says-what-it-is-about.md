# ADR 44: The live line says what the Orbi is doing, and about what

## Status

Draft (2026-12-27), for the maintainer's review.

## Context

The live line translated every tool call by itself ("Durchsucht Dateien", "Führt ein kleines
Programm aus"). The task never appeared, and the line changed with every call. The maintainer
wants one sentence in first person that says what the Orbi does for the user.

## Sources considered

| Source | Decision |
| --- | --- |
| Tool name and detail (all four harnesses) | Kept. Fixed first-person sentences; search words and web hosts carry the topic. |
| `botctl task now "…"` | Added. The Orbi's own sentence, without an extra model call when chained before the next command. Every harness can run it. |
| The announcement with `botctl say` | Not used as the sentence: it already stands in the chat right above the line. |
| Raw model text between tools | Not used: it never reaches the chat (maintainer, 2026-11-29). |
| Claude Code's command `description`, task lists of Claude Code, Codex and Cursor, Antigravity's `toolAction`/`toolSummary` | Not used: not in first person, language not certain, and not verified with a real run for this draft. |
| A small model that writes the sentence | Not built: it costs the user's quota. |

## Decision

- `crates/server/src/live_line.rs` decides what shows. Order: a card that waits for the user, the
  Orbi's own sentence, a step that says something, a step that says little.
- A change waits until the current sentence has shown 4 s (about twice the reading time of 50
  characters); the first ones of a run and the Orbi's own 1.2 s. Waiting states show at once.
- The Orbi's sentence holds for 120 s against later steps; one long step keeps it. After that the
  next step shows. Writing an e-mail or asking shows over it for 30 s.
- A telling step holds 30 s against a step that says little.
- The sentence is free model text: `status::own_sentence` drops it whole when it holds anything
  like a path, address, command, code or secret, a vault value, or the words of the last message.
  It cannot tell reworded content of a foreign mail or page from the Orbi's own words.
- The first sentence of a turn says only who started it.
- The topic is stored as a step of kind `topic`.

## Consequences

Without a prompt line that names `botctl task now`, the line shows the fixed step sentences.
