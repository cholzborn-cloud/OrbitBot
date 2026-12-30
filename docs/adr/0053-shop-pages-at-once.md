# 53. Shop pages are read at once, and only from the open internet

Date: 2026-12-30 · Status: draft (waits for the maintainer) · Builds on [ADR 29](0029-step-7-scope.md) and
[ADR 49](0049-product-options-from-the-page.md)

## Context

`botctl product` read one page after the other through `agent-browser`. A shop that never answers held all others for
30 to 45 seconds. A page that led on to a private or local address was read like any other.

## Decision

- **Every page gets a tab of its own**, over one DevTools connection to the Orbi's open browser: four at once, two per
  shop, nine seconds each. The tabs share the Orbi's profile, so a shop shows what it shows the Orbi elsewhere. A separate
  browser context would close itself, but without the Orbi's cookies.
- **The tabs always go.** A stop and the harness's time limit may end `botctl` without a word. A second process
  (`product/keeper.rs`) knows the tabs, hears that `botctl` is gone and closes them. Without it no tab is opened.
- **A tab that crashes is opened once more**, with the same checks.
- **The old way stays** for what the new one could not read: no DevTools address, no connection, a browser that went
  away in between, or a tab that crashed twice. Both share the 95 seconds.
- **Every address is checked before the browser asks for it**, also each one a page leads on to (`product/guard.rs`):
  all addresses its name stands for must be public, by the same rule as the price watch (`public_net.rs`). The computer the
  page came from is checked too, because a name can change what it stands for.

## Consequences

- `tungstenite` is a direct dependency now. It was in the server already, through axum.
- The old way checks the address it starts with, and sees only afterwards where the page ended. A private address the page
  leads to is asked for there, but what it says is not read.
- Behind a proxy the browser does not say which computer a page came from. Then the look at its name has to do.
- A name that only the proxy knows is not read.
- The limits hold for one call. Two at the same time open up to eight tabs.
