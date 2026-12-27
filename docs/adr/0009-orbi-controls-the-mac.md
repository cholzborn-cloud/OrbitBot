# 9. An Orbi controls the maintainer's Mac as a second computer

Date: 2026-11-29 · Status: accepted · Decided by: the maintainer

## Context

On 2026-11-29 the maintainer asked Romy to move a file from `~/Downloads` into
another folder and delete the old copy. Romy correctly refused: Orbis run in their
Docker sandbox on the VPS, the native app's SSH tunnel only forwards VPS → Mac (`-L`),
the Mac bridge (`bridge.sock`) is only reachable by a `botctl` running on that Mac, and
`share/prompts/modules/computer.md` says access is limited to the browser
(`SOURCES.md` excluded native Mac tools as Orbit-only).

The maintainer now wants: an Orbi can do anything on the maintainer's Mac **and** keeps
its own computer (the sandbox).

## Decision

- Every Orbi has two computers: its own sandbox (unchanged) and, while the app is connected,
  the maintainer's Mac. There is no per-Orbi switch.
- Transport: the native app adds a reverse forward of its bridge socket to its existing
  SSH connection. The socket on the VPS is reachable only by the server account. It is
  never mounted into a container.
- Every Mac action goes `botctl mac …` → `/api/orbi/mac/*` → `crates/approvals` → Mac.
  The server is the only path, so risk checks and approval cards always apply.
- Actions run inside OrbitBot.app, so macOS permissions belong to OrbitBot.app.
- Deleting on the Mac means moving to the Trash. Permanent deletion always needs an
  approval card.
- Modelled on Cloudroom: `botctl mac run|pull|push` plus GUI. Unlike Cloudroom there is
  no switch and no per-chat card: access is always on and approved automatically. Orbis
  ask only before sending in the maintainer's name, buying or paying, permanent deletion,
  and account or security settings (Cloudroom's list).
- GUI control uses the bundled Cua Driver (MIT, Swift binary) for background,
  accessibility-tree control. This is a reasoned exception to ADR 3 (Rust first): a
  Rust rewrite of a mature macOS GUI driver is not sensible.

This ADR supersedes the "native Mac tools belong to the Orbit app" line in
`share/prompts/SOURCES.md` for OrbitBot.

## Consequences

- While OrbitBot.app is connected, every Orbi can do almost anything on the Mac without
  asking. The off switches are quitting the app and, in the settings, **Orbis may use this Mac** (in the menu until 0.5.14;
  the menu bar now holds the main Orbi as a template image, a message to it, open approvals and the last active Orbis).
- If the app is closed or the Mac sleeps, Mac commands fail fast with "Mac not connected".
- The app must be signed with a stable certificate, or macOS drops its permissions on
  every rebuild.
- Added 2026-12-07 (night plan of step 6): if `Mac not connected` stops a turn that serves the user,
  the server remembers the Orbi and wakes it once with an event when the Mac is connected again
  (a check every 10 seconds). It does not wake after newer words of the user or after a day (6 hours
  before 0.5.12), and then the chat says so. The wait survives a restart. A paused Mac counts as away. The Auftrag shows `waiting_mac` meanwhile. Only `botctl mac ui` tool
  calls need the screen: one Orbi holds it until 60 seconds after its last call, and another gets
  `409 mac_busy`. `describe`, `run`, `pull` and `push` need no lock. See [ADR 22](0022-auftraege.md).
