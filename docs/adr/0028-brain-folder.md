# 28. The Brain: a folder on the Mac, memory without one

Date: 2026-12-08 · Status: accepted · Decided by: the maintainer (Orbis should use the personal notes folder as their brain)

## Context

Orbis know only their own `MEMORY.md` and the shared `USER.md`. The maintainer keeps his notes in a
folder on the Mac and wants Orbis to search, read and write there. [ADR 2](0002-fresh-start.md) keeps
personal notes out of OrbitBot by default. (The brief called this ADR 22; 22 to 24 are taken on other branches.)

## Decision

- **A folder the user picks himself is the explicit opt-in that ADR 2 allows.** Nothing is read from any
  notes folder until the user chooses one under Einstellungen → Personalisierung (`settings.brain`, default
  `null`). `Trennen` sets it back to `null`.
- **No folder: the memory is the Brain.** `botctl brain search|read` look in the Orbi's `MEMORY.md` and the shared
  `USER.md`. `brain write` writes nothing and answers `409 brain_memory_mode`; Orbis keep writing to `MEMORY.md` as before.
- **Folder chosen on the Mac: that folder is the Brain.** The folder dialog runs on the Mac (`POST /api/brain/pick`).
  Search, read and write touch only that folder, through the Mac bridge. `MEMORY.md` stays alongside as the Orbi's own memory.
- **Mac offline: no fallback.** The answer is `503 brain_offline` ("Brain gerade nicht erreichbar"). Silently using memory
  would let an Orbi think the notes do not exist, or write facts to the wrong place.
- **Writes need no approval card.** The user connected the folder for this, and `replace` first copies the old file to
  `06 Archiv/Orbit-Sicherungen/` in the folder. `create` never overwrites, `append` only adds. Permanent deletion is not offered.
- **Another Orbi's request is not the user's (added 2026-12-22).** In a relayed turn ([ADR 16](0016-one-approval-per-request.md),
  D20) searching and reading the folder needs one card for the whole delegation, and every write its own.
- Paths are relative `.md` paths inside the folder: no `..`, no absolute path, no symlink out of it (`brain_bad_path`).
  All returned text is masked like other Orbi output.

## Consequences

- Orbis can change the user's notes without asking each time. The backup limits the damage of a bad `replace`, but a bad `append` stays until the user removes it.
- Folder work needs the Mac app to be connected ([ADR 9](0009-orbi-controls-the-mac.md)); on the VPS alone only memory mode works.
- Known limits: plain-text search of at most 50 hits (without the backups), no ranking or synonyms; a note with a vault value in it cannot be replaced, since the Orbi reads that value as dots (`409 brain_hidden_values`); one read from the folder is at most 64 KB because the Mac bridge cuts its output there (larger notes: `--heading`, the section is cut on the Mac; else `413 brain_too_large`), memory files read up to 200 KB, writes up to 100 KB;
  only Markdown files; the backup folder name assumes the maintainer's folder layout and is created when missing;
  no history beyond the backup of `replace` (written through a temporary file, then moved over the note); the Orbi's own sandbox never sees the folder, only `botctl brain` results.
