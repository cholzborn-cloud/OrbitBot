# 41. The memory is tidied in the background

Date: 2026-12-24 · Status: accepted · Decided by: the maintainer (on by default, 30 days to bring back)

## Context

`MEMORY.md` of each Orbi and the shared `USER.md` only grow. Doubled lines and finished steps cost prompt space.
A first version let a small model name what was doubled, contradicted or outdated and merge lines. Its review lost
real facts, also with a real model: same-named subheadings of two people were mixed up, word lists did not protect
everyday facts, and merged lines changed their meaning.

## Decision

**Rather too little goes than one fact is lost. The server decides, the model only suggests.**

- **On by default.** Since 2026-12-27 it follows the switch "Proaktiv" (`GET/PUT /api/checkin`); it has no switch or setting of its own. The connected Brain folder (ADR 28) is not touched.
- **Nothing is rewritten.** No merging, no shortening, no judging of contradictions. Kept lines stay byte for byte.
- **Outside the work log only an exact double goes,** found by the server alone: a bulleted item that says, sign for
  sign, what the item right before it says (only the bullet and the space at the ends aside). Both start at the margin,
  nothing hangs on either (no further line, sub list, code block or table), neither reads like a heading (ends with a
  colon, bold, a single word), only blank lines stand between them, and it holds no number or amount (the same line
  twice can be two payments). What an item means can hang on anything around
  it, so no further rule guesses. Plain lines, numbered steps, tables and code are never removed.
- **The work log** is a section headed exactly "Arbeitslog", "Work log" or "Log". A step there goes only if all of this
  holds: it starts with a date at least 7 days old, has a word like "angefangen" or "bestellt", has no other date or
  time, no negation, nothing about the future, access, health, promises or money, is not protected by the older word
  lists, and a later entry under the same headings, not itself a step, names everything it was about and says no negation, cancellation or trouble. Only these steps,
  each with that later entry, are shown to the model, which names the finished ones. Without such a step no model runs.
  Undated logs are left alone.
- **Never removed, not even as a double:** vault values, access data and what the user brought back.
- **Rare and cheap:** per file at most once a day, only when 8 entries are new or it is 6 kB long and changed, between
  1 and 6 o'clock after 2 hours without a message (a server that saw no night for a day, because it was off: at the next quiet moment). Files over
  64 kB are left alone.
- **Safe writing:** before a write the old file goes into the database; the file is written only if it is unchanged
  and its Orbi rests (for `USER.md`: every Orbi). `MEMORY.md` is written in place because the container mounts this
  file itself. After the write the old version is deleted at once. After a restart the bytes are compared: a half
  written file gets its old text back; a file that is neither old nor new is left alone and its old version kept for
  30 days. Bringing an entry back goes the same way.
- **30 days:** removed entries, and only those, are listed in Settings, "Knowledge", with "Bring back" and "Delete" (after a question).
  An entry comes back under the same headings and never inside a code block. A deleted Orbi takes its entries along.

## Consequences

Contradicted and overtaken facts stay; an Orbi corrects them in the conversation, as before. Rewordings of the same
fact stay. The work log shrinks only where entries carry dates. Little is gained per night, and nothing is made up.
