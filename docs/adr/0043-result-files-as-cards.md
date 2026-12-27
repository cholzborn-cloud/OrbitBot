# 43. Finished files are cards, the original on the Mac opens

Date: 2026-12-27 · Status: draft (waits for the maintainer) · Widens [ADR 25](0025-open-files-on-the-mac.md)

## Context

An Orbi that made a presentation on the Mac named it only as a path chip. A press copied the path and the file was
missing under "Files". Nothing on the server turned the path into a file of the chat.

## Decision

- **The server looks at the paths a chat message names before it posts it** (`say` and the closing text,
  `crates/server/src/result_files.rs`), for at most 3 s, so the cards arrive with the message. After the turn it looks
  again for what took longer. A late card goes onto its message while nothing stands below it, else it is a new block at
  the bottom: nothing the user reads moves. Only
  result kinds count (office, iWork, PDF, CSV, pictures, audio, video). Scripts, programs, HTML, SVG, Markdown and plain
  text stay chips.
- **A file in the Orbi's own area** that changed since the order began becomes a normal attachment (a copy, at most
  25 MB). The preview has a download button.
- **A file on the Mac** becomes a card only when all of this holds: the Mac says it is a regular file and no link; its
  change time falls into a `botctl mac ...` call of an Orbi made since the order began; the kind is on the list. The card
  is a row in `attachments` with the path (`mac_path`) and no bytes (`only_mac`), so a file of any size works and the
  original is never copied. When the same content was attached with `say --file`, that card gets the path instead of a
  second card.
- **This shows timing, not authorship.** A file the user saved while an Orbi ran a command on the Mac would pass. It
  still only opens a document of the listed kinds, and only on a press. A path from a mail or a page to an older file
  stays a chip without any action but "copy path".
- **Only the server registers a path.** No route of the page or of an Orbi takes one.
- **The page still sends only ids** (ADR 25). The app command `file_original {id, reveal}` asks
  `GET /api/attachments/{id}/original` through its tunnel and checks by itself: absolute path inside the user's home, not
  in a hidden folder or in `Library` (iCloud Drive and `Library/CloudStorage` excepted), no link anywhere on the way, a
  regular file, a kind on the list. It opens with a program from the list macOS gives (no bare `open`), or shows the file
  in Finder. Programs and scripts are never opened.
- **No quarantine mark on originals.** The mark is how ADR 25 keeps macros in check, and the app must not change a file of
  the user. So the old macro formats (`doc`, `xls`, `ppt`) and `odt`, `ods`, `odp` are only shown in Finder. Modern
  `docx`, `xlsx`, `pptx` hold no macros.
- **A browser without the Mac app** says the file is on the Mac. The server does not pull it.
- Removing such a card removes the entry only, never the file on the Mac.

## Consequences

- The same version of a file is shown once per order; an improved one gets a new card. Under "Files" one original on the
  Mac is one row, the newest.
- Paths are not compared as text to what the Mac says: either spelling of an umlaut works (the script checks every
  folder for a link instead).

- A Mac that is paused or gone when the turn ends: the path stays a chip. Nothing is tried later.
- A second Mac connected to the same server may hold another file under the same path. The app opens what lies at that
  path on the Mac it runs on.
- Mac windows are kept in memory: after a server restart in the middle of a turn the path stays a chip.
- iWork files saved as folders (packages) are not regular files and stay chips.

## Open decision

"Show in Finder" for a file that is only mentioned would mean the app takes a path from the page. Recommendation: no.
The chip keeps "copy path".
