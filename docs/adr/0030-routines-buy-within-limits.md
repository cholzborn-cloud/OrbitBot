# 30. Routines may buy within a limit (phase F)

Date: 2026-12-09 · Status: accepted · Decided by: the maintainer (D4 = yes of [ADR 29](0029-step-7-scope.md))

This ADR narrows [ADR 12](0012-no-always-allow-for-risky-reasons.md) (no always-allow for geld) and [ADR 16](0016-one-approval-per-request.md) (every purchase asks; routines never inherit a waiver). Both stay in force everywhere else.

## Decision

A routine may pay without a card only through a purchase grant, and only through the server-owned pay path. Nothing the model says or writes can create, widen or use a grant.

## Grant creation

- The Orbi requests a grant with `botctl grant request --routine R --per-order CENTS --per-month CENTS --origin https://shop --payment <vault id> --address <vault id> [--days N≤90]`.
- The server posts the existing approval card: reason geld, kind grant:<id>, alwaysAllow false, expires after 15 minutes, never closed by a user message. The text reads, for example, "Kauft alle 3 Wochen Kaffeebohnen bei <domain>, höchstens 15,00 € pro Kauf, höchstens 45,00 € im Monat, bis <Datum>."
- Only "Erlauben" activates it: the decide() grant: branch writes purchase_grants.active_at.
- Grant routes: GET /api/routines/{id}/grant is Free. POST and DELETE are bridge Never, so Orbis cannot call them through botctl app. The user can revoke in the routines list.

## Data

- purchase_grants(id, routine_id FK cascade, per_order_cents, per_month_cents, currency, payment_entry, address_entry, origins JSON, approval_id UNIQUE, active_at, expires_at ≤ created+90d, revoked_at, created_at), index (routine_id).
- Limits live only in this table.
- order_events records every grant use with actor "grant:<id>".

## Enforcement

One function `shop::authorize(order) -> Grant | Card`. The order pays without a card only if all of these hold:

- order.run_origin == "routine" and order.routine_id equals the routine of the running turn, taken from server state and never from the request;
- the grant is active, not expired and not revoked;
- the shop origin is in origins;
- the address and payment entries equal the pinned ones;
- the currency matches;
- the total is ≤ per_order;
- SUM(total_cents) this calendar month (Europe/Berlin) over paid, paying, waiting_3ds and unknown, plus this total, is ≤ per_month;
- a pay recipe exists for the origin.

Anything else falls back to the normal D2 order card. That card is a background card: it expires and is posted to the direct chat. (Since [ADR 31](0031-pay-card-in-chat.md) D1 that card is the pay card.)

## Pay path for routines (option C without CDP)

- A short-lived container `orbitbot-pay-<orderid>` from the instance's SANDBOX_IMAGE: no API socket, no bot dir mount, --cap-drop ALL, no-new-privileges, memory 1g, label orbitbot.pay=<instance id>, so the Orbi containers' require_managed never treats it as theirs. It is removed after 10 minutes at most.
- The server drives it with `docker exec -i <c> agent-browser batch --json`. Card number, expiry, CVC and holder go only through stdin, never argv or env. Steps: open checkout URL; read the total from the recipe's total selector; compare it to the pinned total (a mismatch gives price_changed and the normal card); fill; click submit once (attempt 0→1 by compare-and-set); read URL and text; match the recipe's confirmation pattern; set paid or declined.
- 3-D Secure or CAPTCHA gives waiting_user and the normal card with "Bitte selbst bezahlen" (path A).
  - **Addendum (2026-12-09, as built):** the pay container cannot show a person its screen and an order is never retried, so a handoff card would have nothing to hand over. A bank confirmation (3-D Secure) or a CAPTCHA after the click ends as `unknown` with the alert "Bitte selbst bezahlen" and a wake-up text to the Orbi, not as `waiting_user`. This deviates from the line above. **The maintainer decides** whether to keep it or to build a screen handoff (open on the maintainer list in step-7-night-2026-12-09.md).
- A restart sets unknown, which is never retried.
- Recipes live in code (shop/recipes.rs) as {origin, checkout_path, total_selector, fields, submit, confirm_regex, decline_regex}. Tonight the only recipe is the test fake shop (SHOP_TEST_ORIGIN, loopback only). Real shops need a reviewed recipe, a cookie bridge for logged-in shops, and a real test purchase. Those are on the maintainer's list.

## Safety

- Card data never reaches the Orbi, the chat, logs, turn_steps or the DB. Only the vault id and last 4 digits appear.
- The pay container runs no model and no Orbi code.
- After each paid order the routine chat gets a status line ("Gekauft für 12,90 €", D1 line).
- Revoke takes effect at once, checked inside authorize under the card_ops lock.
- Only a run the clock started (`schedule`, `catch-up`) may use a grant; mail, webhook and manual runs get the card. A routine with a mail trigger cannot hold a grant, and changing a routine's instruction, schedule, trigger or group ends its grant.
  - **Addendum (2026-12-15):** a rename by the Orbi ends the grant too, since the name is part of each run's prompt; the user's own rename keeps it. A turn resumed after a restart never uses a grant: its order gets the pay card. The same holds for a turn cut off by a pause, a message of the user or a usage limit (2026-12-22). `?testTrigger=schedule` (test mode only) is ignored when an Orbi calls the route through `botctl app`.
- A container-paid order ignores every status report of the Orbi until the container has settled it.
- Test proof uses only the fake shop on 127.0.0.1 inside the pay container with the published test cards: 4242 4242 4242 4242 is accepted, 4000 0000 0000 0002 is declined. Never real shops or real money.

## Conflicts stated plainly

- This is the first path where money moves without a card per purchase.
- ADR 12 and 16 get an addendum pointing here.
- The plan's precondition (option C live and 4 weeks of order cards first) is waived by the maintainer's D4 decision. The risk is reduced by the recipe allowlist: no real shop can be paid by a routine until the maintainer approves its recipe.

## Addendum (2026-12-10, ADR 31)

Since 0.5.12 no new security code is stored and none is used, also not one saved earlier (an old one stays in the record and in backups until the entry is edited or deleted); a shop that asks for one goes back to the user ([ADR 31](0031-pay-card-in-chat.md#change-for-0512)). This replaces the last sentence below. In between, from 2026-12-11 until 0.5.12, a card the pay card saved kept its CVC, encrypted in the vault.

[ADR 31](0031-pay-card-in-chat.md) D2: a card saved in the vault from now on keeps no CVC. A routine that pays with such a card cannot pay at a shop whose recipe asks for a CVC: the server sends no empty CVC, cancels the order and falls back to a pay card for the user (`pay_c::run`, test `a_new_card_without_cvc_never_pays_a_shop_that_asks_for_one`). A card saved before ADR 31 keeps its stored CVC (editing it never writes a new one) until the entry is deleted.

## Addendum (2026-12-27, 0.5.15)

The vault keeps the security code again ([ADR 31](0031-pay-card-in-chat.md#change-for-0515-maintainer-2026-12-27-the-security-code-is-stored-again)): a routine that pays with a card holding a code
can pay a shop that asks for one, within its approved limit. Without a code the pay card comes as before.

## Addendum (2026-12-22)

A one-time routine's run at its moment (`once`) may use a grant too: only the clock creates it, which is the reason given above for `schedule` and `catch-up`.
