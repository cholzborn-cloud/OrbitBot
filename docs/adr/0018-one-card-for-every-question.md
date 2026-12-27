# 18. One card for every question

Date: 2026-12-01 · Status: accepted · Decided by: the maintainer

## Context

Question cards, question groups, approvals and handoffs each had their own look and code. The
maintainer pointed at the HeroUI Pro Approval Card and asked: "Kannst du diese karte als
freigabe karte bauen am besten für alle karten diese karte und diese custom karte so das orbis
zu allem mit ner karte fragen können und die praktisch selbst bauen und gib mir dann alle
möglichen karten in nem browser fenster zum durchklicken".

## Decision

- **One card.** `core/approval-card.js` and `core/approval-card.css` rebuild the anatomy, props,
  states, keys and CSS variables of the HeroUI Pro Approval Card without React or Tailwind
  ([ADR 3](0003-rust-first.md)); colours and type come from `core/tokens.css`. Every question card
  (one or several in a row) is this card; approvals and handoffs use its shell.
- **Orbis build it.** `botctl question` takes `title`, 2–9 options with `description`,
  `selectionMode`, `allowCustom`, `allowSkip`, yes/no cards without options, text-only questions,
  and up to 10 questions as one card to click through. All answers go out in one message.
- **Approvals stay the server's.** A yes/no card is never an approval: risky actions still ask
  only through `botctl approve` ([ADR 12](0012-no-always-allow-for-risky-reasons.md),
  [ADR 16](0016-one-approval-per-request.md)). Approval cards take clicks only, no keys. A card
  answer repeats the Orbi's own question, so it never counts as the user's own words when the
  server decides whether a card can be skipped.
- **Gallery.** `tests/web/gallery/cards.html` shows every card, live, with the `botctl` call
  that builds it and what the Orbi gets back (`node tests/web/gallery/server.mjs`, then `/gallery/`). The gallery page and its server are not part of
  the public repository.

## Consequences

- A single question now takes a pick and "Senden" (before: one click sent it), as in the
  Approval Card. The typed answer is an always-visible field instead of an "Andere Antwort" row.
- This leaves the Figma question and approval layout ([ADR 8](0008-figma-app-one-to-one.md)) for
  these cards; [ADR 15](0015-clarity-before-figma.md) covers the trade.

## Note 2026-12-22

A batch approval card ([ADR 34](0034-batch-approvals.md)) may carry questions. Their answers come back
with the decision, not as a message of the user, and allow nothing.

## Note 2026-12-27: when an Orbi asks, and the card "how do we go on"

The maintainer wants a question card when an order is really very unclear (two readings lead to
quite different results and looking things up does not settle it), not for every message.

After a larger result with several sensible next steps an Orbi may offer 2 or 3 of them as a quiet
question card marked `next`. It goes along with the result in one call (`--next` on `say --final` or
`show`), so both appear together. The server holds the limits (only after an order of the user in
the Orbi's own chat, only after a larger result, never after a result with buttons of its own, only
one, nothing else waiting), so they do not depend on a prompt. Preliminary, the maintainer still
confirms: an analysis of real orders showed the card would else follow up to 65 % of them. Nobody is ever reminded of it: writing on hides it, dismissing it starts no turn.
The size limit (300 characters, a result card or a file) is a floor; the prompt judges the rest.
