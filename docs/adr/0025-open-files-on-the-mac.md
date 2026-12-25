# 25. Open files on the Mac

Date: 2026-12-08 · Status: accepted · Ordered by: the maintainer (package "Vorschau und Öffnen mit"); the widening of
[ADR 7](0007-adopt-old-orbit-app-ui.md) below is part of his order

## Context

The preview window shows pictures, PDF, media, text, Markdown, CSV, JSON and HTML source in the page. For
office and iWork files (docx, xlsx, pptx, pages, numbers, key, rtf) a browser has nothing to show, but the Mac
app can ask macOS: a thumbnail (Quick Look) and the list of apps that open the file ("Öffnen mit", "Im Finder
zeigen"). ADR 7 allows the server UI only commands that "cannot run code, read files or change the SSH target"
and says to look again when the allowlist grows. These commands write a file to the Mac and start an app.

## Decision

- Three new app commands for the server UI: `file_open_with_apps {id}`, `file_open_with {id, app}`,
  `file_thumbnail {id}` (`apps/macos/src/files.rs`). Each runs the usual `guard()` first.
- **Only ids and entries of a list the app handed out.** The page names an attachment id (`[0-9a-f-]`, at most 40
  characters); the app fetches `/api/attachments/{id}` itself through the tunnel port, never a URL or path of the
  page. `file_open_with` takes `app` = `"finder"` or exactly one app path from the list returned for that id
  before; anything else, and an id without a list, is refused. Rust tests cover it.
- The app list comes from `osascript -l JavaScript` with a fixed script (`NSWorkspace`); the file path goes in as
  `argv`, never into the script text. Opening is `open -a <app> <file>`, Finder is `open -R <file>` (all paths are absolute, so
  none reads as an option; a macOS-only Rust test runs the real `osascript` and `xattr`).
  Thumbnails come from `qlmanage -t`. No new dependency.
- Files go to `~/Library/Caches/dev.orbitbot.Orbit/files/s<hash>/<id>/<cleaned name>` (no macOS permission prompt). Folder 0700, file 0600, existing links are replaced, never followed, at most 25 MB, status
  200 only. The name is one path part (no `/`, `\`, `:`, control characters, no leading dots, 120 characters).
- Every saved file gets the `com.apple.quarantine` mark, so macOS warns before it runs anything downloaded. If the mark cannot
  be set, the file is not kept.
- Apps, scripts, installers and shortcuts (`app`, `command`, `sh`, `pkg`, `dmg`, `scpt`, `workflow`, `jar`,
  `webloc`, `url`, `prefpane`, `kext`, `shortcut`, scripts of any language, disk images, profiles, HTML and SVG) get no app
  list: only "Im Finder zeigen". This is a **positive list** (`OPENABLE` in `files.rs`): only office and iWork files, PDF,
  pictures, audio and video and plain text (txt, md, csv, tsv, json) get an app list. A block list was not enough: macOS lists an
  interpreter or launcher (for example "Python Launcher") for a `.py` and would run it. A Rust test covers the list.
- Thumbnails only for office and iWork files (`THUMBNAILABLE`), never for HTML or SVG.
- A copy that already is in the cache folder is never fetched or written over: the user may have edited it with "Open with".
  Calls for one id take turns (a lock per id). The file is written to a temporary name and linked into place only when
  nothing is there, and a transfer shorter than its `Content-Length` is refused.
- The copy of an id is the file the `.saved` note names (size, time and the file name as saved), never "the first file in
  the folder": a lock file like `~$bericht.docx` or a "Save as" next to it is never taken for it. Without a name in the
  note, a folder counts only with exactly one regular file. If the note cannot be written, the copy is not kept.
- The cache is ordered by server first: `files/s<hash of the SSH target>/<id>/`. After "Server wechseln" an equal id on the
  old server is another file. Copies from before sit directly under `files/` and are swept like the rest. If another call
  saved the same file first and no note exists, the note is written for the bytes just fetched, so the folder gets cleaned up.
- Cleaning up: once per run of the app, folders of copies that nobody changed and nobody used for 7 days are removed (a
  `.saved` note remembers size and time as saved; a changed copy stays). "Used" is every call that hands the copy out
  ("Öffnen mit", preview): it renews the note's time. An id that a call is using right now is skipped. macOS clears caches only when space runs short.
  A file deleted on the server stays on the Mac until then.
- **Download** (link in the chat and in the preview window): the web view reports the click and saves nothing itself. The app
  accepts only `/api/attachments/{id}` on the tunnel port, fetches the file like above and saves it in the Downloads folder
  under a free name, with the quarantine mark, then shows it in Finder. macOS asks once for access to that folder.
- A server with a password (`AUTH_PASSWORD`) answers the app with 401: "Öffnen mit" then fails with a plain
  message. The page does not hand file bytes to the app.

## Consequences

- In the Mac app, merely viewing an office file in the preview window (`file_thumbnail` fetches it) leaves a copy under
  quarantine in the cache for up to 7 days after the last use, not only "Öffnen mit".
- A compromised server UI can still call the commands without a click. What it gets is limited to: files that
  are attachments on that server, apps macOS itself lists for them, the quarantine mark, and an app list only for the
  kinds on the positive list (documents, pictures, media, plain text). It cannot name a path, an app or a command of its
  own, read a file of the Mac or change the SSH target, and it cannot start a script or an app that way. Not tested live:
  whether a document with a macro (docx, xlsx) opened in Office runs it; Office asks first for files with the quarantine mark.
- `access.rs` (`SERVER_COMMANDS`, 15 entries), `build.rs`, both capability files and `generate_handler!` change together;
  the existing tests for each stay.
- `qlmanage` and `osascript` are tools every Mac has but not stable interfaces: every call has a time limit and
  the preview falls back to a card with a download.
