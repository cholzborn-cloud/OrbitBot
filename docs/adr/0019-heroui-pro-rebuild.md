# 19. Design replaced by a HeroUI Pro rebuild

Date: 2026-12-01 · Status: accepted · Decided by: the maintainer

## Context

The maintainer wants one new, consistent design for the whole web UI (`crates/server/assets`,
also loaded by the Mac app), built from the HeroUI Pro components wherever one fits. His
decisions on 2026-12-01: replace the design (no switchable second design; the old one is kept in
the tag `backup/vor-redesign-2026-12-01`), rebuild the components truly 1:1 (look, parts, states,
keys, motion) as thin ES modules and CSS, no React, no Tailwind, no new dependencies, and show
every rebuilt element in every state in a local gallery next to the HeroUI reference.

## Decision

- **Look.** The colour, line, state and shadow tokens of `core/tokens.css` point at the HeroUI
  default theme (light and dark), measured with `getComputedStyle` on the live HeroUI docs. The
  OrbitBot token names stay, so existing CSS keeps working. Radius and spacing follow HeroUI
  (`--radius` 8 px, `--spacing` 4 px); the type ramp and Inter stay.
- **Accent.** The app uses HeroUI's blue for actions and focus, with white primary actions in setup. Each Orbi's own
  colour stays on its bubbles, avatars and cards (`--bubble-bg`), so Orbis stay recognisable.
- **Icons.** Web and native controls use the MIT-licensed Gravity UI Icons.
- **Components.** Each rebuilt component is `core/<name>.{js,css}` with the HeroUI BEM classes,
  slots, CSS variables and React Aria data attributes (`data-hovered`, `data-pressed`,
  `data-selected`, `data-focus-visible`, `data-disabled` …), so the gallery can force any state.
  Shared primitives (button, pressable highlight, popover, menu, list box, kbd, chip, separator)
  are in `core/heroui.css`; every overlay opens through `core/popover.js`.
- **Measuring, not copying.** Reference screenshots and measured rules come from
  `tests/web/gallery/measure-heroui.mjs` and stay local (`/tmp/hui-ref`, never in Git). The CSS is
  written by hand from the measured values; the compiled HeroUI Pro CSS is never copied (paid
  licence, public repository).
- **Gallery.** `tests/web/gallery/server.mjs` serves `/gallery/components.html`: every component
  in every state, light/dark and reduced-motion switches, the HeroUI reference beside it, and
  the real app with test data. Neither script is part of the public repository.

## Consequences

- This ADR replaces the look parts of [ADR 7](0007-adopt-old-orbit-app-ui.md) and
  [ADR 8](0008-figma-app-one-to-one.md) (colours, radius, shadows, controls). Their structure and
  behaviour parts stay, and [ADR 15](0015-clarity-before-figma.md) (clear use first) still applies.
- [ADR 3](0003-rust-first.md) still applies: plain HTML, CSS and thin JavaScript, no build step.
- Elements without a place in today's app, or that would need backend or API work, exist only in
  the gallery until the maintainer decides.
