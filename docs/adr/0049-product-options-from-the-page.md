# 49. Product options come from the shop's page only

Date: 2026-12-27 · Status: draft (waits for the maintainer) · Builds on [ADR 29](0029-step-7-scope.md) and
[ADR 31](0031-pay-card-in-chat.md)

## Context

The cart knows variants, but the product window showed none: no color, no size. The maintainer wants to choose everything the
shop lets one choose, and to see nothing where there is no choice.

## Decision

- **The server reads the options** from the product page: schema.org first, then the data of the shop system, last the
  labelled fields of the add-to-cart form (`product_variants.rs`). Options an Orbi writes into a card are dropped. It may
  only say which variant to preselect.
- **Nothing is guessed.** A price the page does not give stays unknown, and such a variant cannot go into the cart. A
  combination counts as impossible only when the page lists all of them.
- **Exactly the chosen variant goes into the cart**, with the price, page and picture of the stored card. If the card says
  something else by now than what the app showed, nothing is put in.
- **Limits:** 4 options, 40 values each, 120 variants.

## Consequences

- A page that builds its choices only with scripts may show none.
- The shop's checkout has the last word on price and stock. Paying still needs the pay card.
