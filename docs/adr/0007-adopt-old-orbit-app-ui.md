# 7. Adopt the old Orbit app's UI, keep OrbitBot's look

Date: 2026-11-25 · Status: accepted, partly superseded by [ADR 8](0008-figma-app-one-to-one.md) · Decided by: the maintainer

> **Amended 2026-11-26 by [ADR 8](0008-figma-app-one-to-one.md):** the "keep OrbitBot's look"
> parts (title, colour scheme, button and icon style, theme) are replaced by the Figma page
> "Orbit · App 1:1". The adopted layout, menus, stack rules and the command allowlist stay.
> The authorised folders of the old repository are listed in [ADR 2](0002-fresh-start.md).

## Context

The maintainer wants the OrbitBot macOS app rebuilt on the old Orbit app
(the `orbit-app` folder of the old Orbit repository, Tauri + React): its layout, menus, sidebar,
right-click menus on Orbis, setup flow, settings and all animations. OrbitBot's
colour scheme, button style and icon style stay. Features only OrbitBot has must
get a fitting place. This replaces the 2026-11-23 agreement in
orbit-comparison.md that old-app features wait for the
end phase.

## Decision

- **Authorised source (ADR 2).** `orbit-app/src` of the old Orbit checkout is an
  authorised reference for UI structure, wording, interactions and motion. Read it,
  never modify it. The account/login parts (`account.rs`, `login.rs`, `LoginGate`,
  the sign-in and code steps) are not adopted.
- **Stack (ADR 3 stays).** No React, Tailwind, Zustand or Leptos. Screens are rebuilt
  as HTML, CSS and thin plain JavaScript in `crates/server/assets/`. State, rules and
  data live in Rust: the server API and the app's Tauri commands.
- **Backend.** Server features the adopted screens need (Orbi look, settings,
  reactions, replies, pins, search, usage, attachments, clear chat) are built in Rust
  in the same effort.
- **Native access.** The server-hosted UI (loopback tunnel origin only) may call a
  fixed allowlist of Tauri commands: permission status/request/settings, open at
  login, notifications and change server. Nothing else. This deliberately relaxes the
  former "remote content receives no app commands" rule.
- **Theme.** OrbitBot's dark palette stays the default. A matching light palette is
  added; Appearance offers System, Dark and Light.

## Addendum (2026-11-25, to be confirmed by the maintainer)

The built allowlist has two commands beyond the list above: `set_background_work` for the
setting "Im Hintergrund weiterarbeiten" (it only toggles whether the app keeps running in
the background) and the read-only `app_status` that shows the two switches. Both stay in the
allowlist until the maintainer confirms or removes them.

Known risk (security review 2026-11-25): the server UI can switch on background work, the
login item and notifications without a native prompt. A compromised server UI could use this
to keep OrbitBot.app running on the Mac. It still cannot run code, read files or change the
SSH target. Accepted with this ADR; revisit if the allowlist grows. It grew by `file_open_with_apps`,
`file_open_with` and `file_thumbnail`: see [ADR 25](0025-open-files-on-the-mac.md) (they write a fetched attachment
to the app's cache and open it with an app of macOS's own list), and by `map_apps` (2026-12-19), which takes no input and
names the installed map apps of a fixed list. With it the page may also hand `tel:` and map links to macOS
(`opens_outside`, `src/access.rs`); macOS asks before it calls a number.
