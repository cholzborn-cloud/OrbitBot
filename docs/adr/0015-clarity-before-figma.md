# 15. Clarity before Figma 1:1

Date: 2026-11-30 · Status: accepted · Decided by: the maintainer

## Context

[ADR 8](0008-figma-app-one-to-one.md) made the Figma page "Orbit · App 1:1" the binding reference
for every screen. A usability test with a "dumbest possible user" found that copying Figma had
left many actions unclear: the model could be picked in three places, plugins had four entries,
signing out was only possible during setup, routines had no form, and four destructive actions
stood next to each other in the Orbi menu.

The maintainer's words on 2026-11-30: „zu viele uneindeutige Aktionen, vieles unnötige …
Anbieter verbinden … total dumm gelöst … alle Änderungen … Design-Optionen, wirklich alles“.

## Decision

- Clear, unambiguous use wins over Figma fidelity. Where a Figma screen has two controls for one
  job, a control without a clear word, or a hidden way to do something, the UI changes, even when
  it then differs from Figma.
- Every action has exactly one clear place and one clear word; an icon-only control has a name
  (`aria-label` and tooltip). No technical terms in visible text.
- All connections live on one settings page "Anbieter": the programs (sign in, sign out,
  install, own key), Composio and plugins, and own MCP servers. Setup uses the same building
  blocks.
- Destructive actions are grouped, red, and their confirmation says what is lost and what stays.
- Colours, icons and motion stay: `core/tokens.css`, the Lucide icons in `core/icons.js` and
  `core/motion.css` remain the only sources. ADR 8's stack rules stay.
  - Superseded by [ADR 19](0019-heroui-pro-rebuild.md): `core/icons.js` now holds Gravity UI Icons.
- For the larger surfaces, two or three design options are kept as images in `design/optionen/` (removed on 2026-12-01 once decided; see Git history)
  so the maintainer can compare them; the chosen one is built.

## Consequences

- ADR 8 still holds for colours, type, spacing and motion; this ADR overrides it only where
  Figma's structure makes an action unclear. Deviations are listed in the
  UI audit report.
