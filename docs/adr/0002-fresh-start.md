# 2. Fresh start: nothing is inherited

Date: 2026-11-22 · Status: accepted · Decided by: the maintainer

## Context

OrbitBot is a new project. The maintainer has an earlier project (Orbit) and personal
notes (a second brain). Their states, plans, decisions, code, data and design must not
flow into OrbitBot by default.

## Decision

- OrbitBot starts from zero. It inherits **no** code, data, design, plans, decisions,
  task lists or status from Orbit, the personal notes or any other project.
- Something from an earlier project is adopted **only when the maintainer explicitly names
  it** for OrbitBot. Each adopted item is recorded in the table below before it is built.
- Earlier projects and personal notes are not a source of requirements for OrbitBot.
  If something there looks useful, ask the maintainer instead of taking it.
- This file is the only list of adopted items.

## Explicitly adopted items

| What | Authorized use |
| --- | --- |
| OrbitBot's two local HTML prototypes | Visual direction for the original OrbitBot demo |
| The layout of the maintainer's earlier Orbit interface | Layout inspiration already reflected in the prototypes |
| Product research and the maintainer's attached architecture image (2026-11-23) | Reference for the workspace concept, integration context and requested architecture comparison; individual changes remain unselected |
| Orbit's Orbi system prompt (2026-11-23) | Wording adopted 1:1 into `share/prompts/`, split into modules ([ADR 5](0005-milestone-1-sources.md)) |
| Orbit's approval rules (2026-11-23) | Ported to `crates/approvals` ([ADR 5](0005-milestone-1-sources.md)) |
| [superbot](https://github.com/davidondrej/superbot) backend structure (MIT) | Structure of the server, adapters, runner and `botctl` ([ADR 5](0005-milestone-1-sources.md)) |
| Earlier Orbit source and documentation (2026-11-23) | Read-only feature comparison and maintainer checklist in `docs/history/orbit-comparison.md` (not part of the public repository); each feature still needs a separate explicit selection before implementation |
| Orbit's plugin design (Composio tool router, search + execute gateway, connect cards, 7 German categories) (2026-11-24) | Design reference, no code copied |
| SuperBot current state incl. its internals notes (2026-11-24) | Reference for vault, plugins and takeover |
| Layout, menus, sidebar, right-click menus, setup flow, settings and animations of the old Orbit app (recorded 2026-11-29, adopted 2026-11-25 by [ADR 7](0007-adopt-old-orbit-app-ui.md)) | Rebuilt as plain HTML, CSS and JS in `crates/server/assets` and `apps/macos/ui`; the account and login parts are not adopted |
| The Figma page "Orbit · App 1:1" (recorded 2026-11-29, adopted 2026-11-26 by [ADR 8](0008-figma-app-one-to-one.md)) | Binding reference for every screen: layout, colours, type (Inter), icons, wording |
| The 25 Orbi figures of the old app (`avatars.gen.ts`) and the Orbi engine in `orbicore.js` (recorded 2026-11-29, step 4) | Figure picker and animated Orbis in the web UI and the setup windows. `orbicore.js` is listed in step 4 as kept from OrbitBot; its engine is `@bible-strong/avatar-core` of [Avatar Lab](https://github.com/smontlouis/bible-strong-avatar-lab), MIT (confirmed 2026-12-22, see [NOTICE](../../NOTICE)) |
| Cua Driver 0.59.5 (MIT, trycua/cua) (recorded 2026-11-29, adopted 2026-11-29 by [ADR 9](0009-orbi-controls-the-mac.md)) | Bundled in OrbitBot.app for GUI control of the Mac; see `NOTICE` |

Other Orbit source, animation and brand assets stay outside the project unless
separately authorized. Later ADRs are such authorizations: ADR 7, 8 and 9 add the rows
above (recorded 2026-11-29, so this table stays the one list). The comparison itself adopts no code, assets or decisions.
