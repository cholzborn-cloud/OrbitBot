# 27. Folders as attachments

Date: 2026-12-08 · Status: accepted · Decided by: the maintainer ("Ordner anhängen über ein Plus-Menü")

## Context

The composer had a paperclip that opened the system file dialog, and files could be dropped on the chat.
Folders were not possible. The Orbi should see the real folder with its subfolders.

## Decision

- The paperclip becomes a plus button with a small menu: "Dateien oder Ordner hinzufügen" in the Mac app, where one system dialog takes both (2026-12-26), and two rows in a browser, whose folder dialog takes only folders. A folder can also be dropped on
  the feed or the composer (`webkitGetAsEntry`).
- A folder is **one attachment** of the type `inode/directory` (column `attachments.files`, additive
  migration). It shows as one chip "Name · N Dateien · Größe", in the composer and in the message, and counts
  as one of the 20 attachments of a message. It has no download.
- On disk it is `attachments/<id>/<Name>/…` in the Orbi's private folder (`stored_entry`). The entry is named
  by the id, never by the name: a name like "Projekt.v2" must not make `drop_old_copies` delete it after 7 days.
- Upload file by file ([docs/api.md](../api.md#attachments)): each request stays under the 25 MB body limit. The files
  go to a staging folder outside the Orbi's reach and are moved into place with one `rename`, so the Orbi never sees a half folder.
- Safety, enforced on the server and tested: only plain relative paths (no `..`, absolute, `\`, NUL, drive
  letter), every level checked with `symlink_metadata` before writing, never a link followed; at most 1000
  files, 500 MB per folder and 25 MB per file; counters in memory per upload.
- Left out: `.git`, `node_modules`, `.DS_Store`, `__MACOSX`, `Thumbs.db` and `.env`/`.env.*` (they hold credentials). Only what lies inside is filtered: the chosen folder's own name is not (the user picks it on purpose).
  The browser skips them before sending and the server drops them again. Files over 25 MB are skipped with a note,
  the rest of the folder goes. `target/`, `dist/` and `.venv/` are not skipped.
- Folders do not go out in drafts (`draft_attachment_folder`). In a group, the other members get a copy of the plain files
  (`copy_tree_plain`, same limits): read folder by folder with `openat`/`O_NOFOLLOW` (no link is followed, not even one swapped in during the copy), built in `DATA_DIR/uploads/` and moved with one `rename`; a failed copy is named in the member's prompt. A folder in `botctl ask` is not passed on, and the asked Orbi is told so. SSH computers still get no attachments.

## Mac app (checked in the sources, wry 0.57.3 and Tauri 2.12)

- `<input type=file webkitdirectory>`: wry's open-panel delegate passes `allowsDirectories` to the macOS panel
  (`wry_web_view_ui_delegate.rs`), so the same input works in the WKWebView. **No native path was built** (no
  `osascript`, no new command, no file access for the page: `access.rs` stays as it is).
- Dropping: Tauri's own drop handler always answers "handled" on macOS, so the page never got a `drop` event
  with files. The main window now calls `disable_drag_drop_handler()`; the `drag-helper` window is untouched.
  Not tried by hand in the running app: a human check of Plus → Ordner and of dropping a folder is still open.

## Consequences

- Empty folders are not sent (only files are). A restart of the server ends a running folder upload; the user picks the folder again.
- The folder chip in messages is not a link and shows no preview.
