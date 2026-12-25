# 29. Step 7 scope: mail, shopping, travel and everyday, teach, 1Password, memory import

Date: 2026-12-09 · Status: accepted · Decided by: the maintainer (unattended night build with the recommendations of the commerce plan and the build plan)

The maintainer asked for an unattended night build with the recommendations of the commerce and build plans, with the overrides listed below.

## Context

ADR 2 says the product research is reference only, so step 7 needs its own scope record (D17). Commerce plan §0, the maintainer's cut of 2026-12-08, supersedes build plan §2 and steps 0.4/0.5: no agent-ui.js or HeroUI port and no orbit-* kinds. Interaction follows the researched assistant app and the look is OrbitBot (core/tokens.css, Gravity icons). The 16 flows in tests/web/gallery/neu.html are the acceptance list (that page is not part of the public repository; the flows are in `tests/web/gallery/neu-flows.js`).

## Decisions

- D1 Result blocks. An Orbi `--final` message may carry one block, stored as messages.card = {kind:"block", v:1, type, ...}. Types: products, flights, hotels, weather, places, map, table, grid, calendar. The block is drawn under the text bubble by crates/server/assets/core/blocks*.js. Server-only types (Orbi gets 403 card_kind_reserved): cart, order. The status line is not a new card. It is {kind:"line", icon, title, text}, drawn by the existing systemHtml in chat.js. This is an addendum to ADR 23: still one message per final, no streaming.
- D2 Every purchase goes through `botctl order` and the server-built money approval (kind order:<id>). That route never calls allowed_without_card. `botctl approve --reason geld` is refused with "nutz botctl order" whenever an order is possible.
- D3 Pay paths.
  - User purchases use path A. After "Erlauben", the server posts the existing handoff card (screen) and the user pays on the live screen (takeover, Orbi paused).
  - Path B (server fill in the Orbi's browser) is never used.
  - Path C (server-owned pay container) is used only by phase F and only for shops with a pay recipe. Tonight that is the loopback fake shop only.
- D4 Yes, routines may buy within limits. See ADR 0030.
- D5 A routine body with trigger.kind=mail is Card(System, "Postfach mit Routine verbinden") in for_body. It is Free only in a user-started direct turn, where the user's own request plus the connect card are the consent. This matches the gallery flow mail-routine.
- D6 / D18 Mail source is server polling of Composio mail tools: 2 minutes from 07:00 to 22:00, 10 minutes at night, at most the 10 newest per poll, dedup by message id. No webhook: no sha2 dependency and no verified public HTTPS domain. /hooks/composio is not built.
  - **Addendum (2026-12-22):** when all 10 are new, the poll reads the 50 newest once more, and the chat says when older mails may have been skipped. Without it a matching mail behind ten newsletters was lost without a word. No paging: those parameter names are unverified.
- D7 At most 5 queued runs per routine and 30 mail runs per hour. Mail from the account's own address and Auto-Submitted mail are skipped. Over the cap the outcome is dropped_cap, with one quiet line per hour.
- D8 No webhook tab.
- D9 Price and availability watch (trigger.kind=watch). The server fetches the page with reqwest and reads schema.org JSON-LD Offer data. A model turn runs only on a hit. At most 20 watches, every 6 hours. SSRF guard: https only; private, loopback and link-local addresses are refused after DNS. The only exception is the test-only env SHOP_TEST_ORIGIN, which accepts only http://127.0.0.1:<port> and is never set in production.
- D10 Flights, hotels and trains are searched read-only with the browser or Composio search, shown as blocks, and booked through the D2 order. No Duffel, LiteAPI or AviationStack.
- D11 Map (replaced on 2026-12-18 by [ADR 32](0032-own-map.md)): server tile proxy GET /api/tiles/{z}/{x}/{y} (Free; disk cache in DATA_DIR/tiles; OSM policy User-Agent "OrbitBot/<version> (+project repo)"; 1 request per second; zoom 0-18) plus a plain img grid and a CSS pin. Pin positions are set as custom properties through the CSSOM. No Leaflet.
- D12 New vault kind `address` with per-field masking (only street, phone and email are secret). `holder` added to payment_card. `travel_document` is added with masking but is not filled yet.
- D13 1Password through the op CLI on the host, behind a trait OnePassword. Until op is installed it reports `onepassword_not_connected`.
- D14 No "Immer erlauben" on 1Password logins.
- D15 Own wording for the import prompt, kept outside share/prompts/ and recorded in SOURCES.md.
- D16 Cart and orders only in direct chats.
- D17 This ADR.
- D19 A dedicated Composio project for OrbitBot is recommended. On the list for the maintainer.
- D20 order: and grant: approvals are not closed by user messages (close_open_cards skips them). They expire after 15 minutes.
- D21 einkaufen.md forbids saved cards and one-click buying in the Orbi's browser, backed by the best-effort click guard classify_browser. Residual risk: the Orbi can bypass the guard with raw agent-browser variants or the X11 screen. Accepted in writing; listed for the maintainer. Further gaps of the guard that remain open as accepted residual risk, pending the maintainer: a batch read from a file (`agent-browser batch < file`) is not parsed; focus and Enter sent in separate shell calls are not joined; encoded text (base64, hex, `printf` escapes) is not decoded.
- D22 Imported memory goes to USER.md (append under the user_md lock).
- D23 Mail routines only in direct chats.
- D24 Recordings and teach artefacts go in DATA_DIR/recordings/<bot>/, outside the sandbox mount.
- D25 No new dependencies tonight: no tokio-tungstenite, no sha2, no Leaflet, no op CLI, no npm package. Each is on the maintainer's list.

## Decisions taken on the night of the build

- D26 New risk reason `kalender` ("Kalender lesen"). Calendar reads (Composio *CALENDAR* list/get/find/view, OUTLOOK_LIST_EVENTS, OUTLOOK_GET_CALENDAR_VIEW) ask once and may be always-allowed. Today these reads are Free, so this is a behaviour change for existing Orbis.
- D27 Block buttons (Kaufen, Buchen, Reservieren, Zur Kasse and similar) only prefill the composer. The user presses Send. No button ever posts a message or calls a generic tool. Cart quantity buttons call PATCH /api/bots/{id}/cart/{item}.
- D28 In path A an order becomes paid only when all three hold:
  - the user tapped "Fertig" on the pay handoff card,
  - the Orbi reports `botctl order status <id> paid --number N`,
  - and, when a sandbox is present, the server probe confirms the page origin equals the shop origin.

  A restart while paying sets `unknown`, which is never retried automatically.
- D29 All click-through and error tests run in a separate test instance on the VPS (port 7421, own DATA_DIR, HOME and SANDBOX_IMAGE tag). Production only gets deploys and read-only smoke checks.

## Overrides of earlier rules

- Money is never waived by the user's words. said_reason(_, Money) returns false in crates/approvals/src/lib.rs, with a backstop at approval_cards.rs:143. This overrides the "Ausdrücklicher Auftrag = Ja" rule in share/prompts/SOURCES.md:73 (2026-11-29) for money only. That entry names `request_asks_for`, which no longer exists; the real functions are allowed_without_card / user_said_covers_listed / said_reason.
- D4 yes (the plan recommended no).
- D11 without Leaflet.
- 1Password fill and login fill use `agent-browser batch --json` on stdin, not CDP, to close P0-3 without a dependency.

Security fixes required before any feature: P0-1 click guard, P0-3 argv leak, P0-4 CSP-safe blocks, P0-5 card buttons, P0-6 bridge and docs test scanning every merged module, P0-7 reserved server secrets (onepassword, dhl, composio_webhook, pay), P0-9 / D20, P0-10, P0-11 feature word step7.

## Consequences

- Step-7 prompts reach an Orbi only when its X-Botctl-Features header carries step7, so the image must be rebuilt once.
- Real-money, real-mailbox, DHL, 1Password and CDP recorder proofs stay open until the maintainer acts.
