# 8. Build the app 1:1 from the Figma file "Orbit · App 1:1"

Date: 2026-11-26 · Status: accepted, amended by [ADR 15](0015-clarity-before-figma.md) · Decided by: the maintainer

> **Amended 2026-11-30 by [ADR 15](0015-clarity-before-figma.md):** clear, unambiguous use wins
> over Figma fidelity where the Figma structure makes an action unclear. Colours, icons and motion stay.

## Context

ADR 7 adopted the old Orbit app's screens but kept OrbitBot's colours, buttons and icons.
The maintainer reviewed the result and decided: "Es soll einfach 1:1 das aus Figma sein."

## Decision

- The page "Orbit · App 1:1" of the maintainer's Figma file is the binding reference for
  every screen, in light and dark: layout, sizes, spacing, colours (Figma variables
  "Orbit Hell"/"Orbit Dunkel"), type (Inter), icons, wording and states. It replaces the
  "keep OrbitBot's look" part of ADR 7; ADR 7's stack rules (plain HTML/CSS/JS, data in
  Rust) stay.
- Store categories follow Figma: Nachrichten, Planung, Dateien, Wissen, Entwicklung,
  Design, Musik.
  Since 0.5.15 every plugin has one category, so three were added: Geschäft, Finanzen and
  Weitere (what nothing else places).
- Where Figma shows something OrbitBot does not have (for example an account sign-in), the
  screen is adapted to OrbitBot's function and the deviation is listed in the changelog.
- `WEB_DIR` lets a development server serve the allowlisted UI files from disk, so UI work
  does not need a rebuild. Production leaves it unset.
- The server UI may additionally start window dragging (`core:window:allow-start-dragging`)
  so the Figma window bar and sidebar top move the window. It cannot do anything else.

## Addendum (2026-11-26, decided by the maintainer)

- No glow or shimmer anywhere in the setup or the Mac connect window, even where Figma shows one.
- Plain language beats Figma wording: no cron expressions (schedules are picked as Einmalig or
  Wiederholt: täglich, werktags, wöchentlich, monatlich plus time; the UI converts to cron),
  no internal ids, tool slugs, JSON, HTTP codes or English server errors in the UI, and
  everyday words instead of jargon ("Von außen starten" instead of "Webhook").

## Addendum (2026-11-30, decided by the maintainer)

- The shimmer and glow styles are deleted from the stylesheets, not only left unused. The Mac
  connect window uses the server UI's colour and field tokens under the same names, and its step
  pair uses the same moving slider as every tab bar.
