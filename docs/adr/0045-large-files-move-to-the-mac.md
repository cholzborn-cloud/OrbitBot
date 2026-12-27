# 45. Finished large files move to the Mac; tidying waits for a short disk

Date: 2026-12-27 · Status: proposed · Decided by: not yet (draft for the maintainer)

## Context

Orbis were told in their prompt to put files over 10 MB on the Mac with `mac push`, compare the size themselves and
delete their copy. `mac push` ends at 200 MB, so large videos stayed on the Orbi's computer. Temporary files went after
two days, also with plenty of room.

## Decision

- **`botctl mac move`** is one command for it, and the server, not the Orbi, keeps the promise: pieces of 4 MiB, a part
  file named after the job (resumable), size and SHA-1 read back from the Mac's disk, then the final name (never
  replacing one), then the Orbi's copy goes while the Orbi is idle, after asking the Mac once more.
- **The only copy never goes.** At the start of a job the server gives the file a second name in `DATA_DIR/outgoing`;
  it is removed only while another name exists or after the Mac confirmed.
- **Up to 20 GB.** Memory does not grow with the size; time and the server's disk do: 20 GB are about half an hour at
  100 Mbit/s and a fifth of a common 96 GB server.
- **Gates like `mac push`**, but a move never asks: replacing and places whose files start by themselves do not exist
  for it.
- **The Mac keeps 5 GB free.** A full, asleep or older Mac leaves the job waiting.
- **Tidying by free space, not by age alone**: below the room the next image build needs, or 10 GB straight on a Mac.
- **One card per file** ([ADR 43](0043-result-files-as-cards.md)). Once the file is on the Mac and the Orbi rests, the
  chat gets its file card as a new block at the bottom, also hours after the answer. A card the answer already has
  counts, so there is never a second one. Kinds the Mac app does not open (archives, for example) get none.
- SHA-1 guards against broken transfers, not against an attacker; it is in the server already, so nothing new is added.

## Consequences

- A job that failed, or still waits after a day, is told once in the chat; a failed one is tried again daily and its
  file is put back at its place. Settings offer "try again" and "cancel"; for a deleted Orbi "save to Mac" or a
  confirmed delete. Nothing is deleted by age: a transfer for a Mac that never comes back stays in
  `DATA_DIR/outgoing`.
- Temporary files can now pile up until the disk runs short; that is what they may use.
- The Mac app must be updated too; with an older one the file waits.
