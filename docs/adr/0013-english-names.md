# 13. English names everywhere in the code

Date: 2026-11-30 · Status: accepted · Decided by: the maintainer

## Context

The code mixed German and English names (`ladeRing`, `st-zeile`, `ziehen.html`, `RiskReason::Geld`)
because the Orbi UI and the Figma design were German. The earlier naming rule only covered new
code and said that existing German names stay.

## Decision

- Identifiers, file names, CSS class names, element ids, `data-` attributes, keyframe names,
  doc comments and log texts are English, in Rust, JavaScript, CSS, HTML and tests. Existing
  German names were renamed in one pass (2026-11-30).
- German stays in text the person sees (UI, the Orbi-facing prompts in `share/prompts/`, the German
  texts in `prompt.rs`) and where the name is a stored or wire contract: the risk reasons on the
  wire, the avatar values, the Figma variable names in `core/tokens.css` and the Orbi colour names
  that build them, the animation states of the bundled engine `orbicore.js`, `localStorage` and
  `sessionStorage` keys, API paths and JSON fields, environment variables and command names. The
  full list is in [CONTRIBUTING.md](../../.github/CONTRIBUTING.md#naming).
- CSS class names keep the short prefixes (`st-`, `pl-`, `ob-`, `oo-`, `rt-`, `sb-`, `lg-`).

## Consequences

- Older ADRs and plans that quote an old name (`schieber.js`, `ziehen.html`, `ladeRing`) describe
  the code as it was then; the new name is the English word (`slider.js`, `drag-helper.html`,
  `loadingRing`). [ADR 7](0007-adopt-old-orbit-app-ui.md) and [ADR 8](0008-figma-app-one-to-one.md)
  are unchanged: the Figma token names still match the design.
- Stored data and the API did not change, so no migration is needed.
