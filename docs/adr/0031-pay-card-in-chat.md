# 31. Pay with a card in the chat, no approval card for purchases

Date: 2026-12-10 · Status: accepted · Decided by: the maintainer (in the chat, 2026-12-10)

This ADR changes [ADR 29](0029-step-7-scope.md) D2, D3 and D12 and narrows [ADR 12](0012-no-always-allow-for-risky-reasons.md) and [ADR 16](0016-one-approval-per-request.md) for user purchases. [ADR 30](0030-routines-buy-within-limits.md) stays for routines. Plan: step-8-kaufprozess-plan.md.

## Change for 0.5.15 (maintainer, 2026-12-27): the security code is stored again

This replaces the section for 0.5.12 and restores the point of the amendment of 2026-12-11.

- A card keeps its security code (CVC), encrypted in the vault like every other value. It is optional: the Vault form
  says that it gets saved, it can be left empty, and "Entfernen" takes it away again.
- A pay card with a saved card that has a code asks for nothing. Without a code it asks once; the typed code is added
  to the entry after a payment that did not end declined, failed, cancelled, expired or with a new price. The pay card
  says so next to the field. A code typed for a saved card replaces the stored one the same way.
- Codes that an old record still holds (saved between 2026-12-11 and 0.5.12) are used again.
- The code never reaches the chat, a log, a process argument, an error text or an Orbi. It is not added to the text
  mask: 3 or 4 digits would blank out prices and years, and no text is ever built from it. `public_facts` says only
  `hasCvc`.
- Every purchase still needs the user's approval on the pay card, or a routine's approved limit (ADR 30).

## Change for 0.5.12

The security-code retention rule from December 11 no longer applies since 0.5.12.
A manual payment needs a fresh verification code. Saving a card keeps number, holder and
expiry only. The server ignores legacy codes and omits them on the next edit. The upgrade
does not rewrite existing records or backups. Scheduled purchases must return to the user
when a shop requires a code. The loopback test shop accepts a blank code for a grant.

## Amendment 2026-12-24 (maintainer): settling an unclear order

An `unknown` order (ADR 29) is no longer the end: the user, and only the user, can say "Ja, wurde bezahlt" on its
order card. This records a payment that already happened; it approves, pays and orders nothing. Orbis, routines and
batch approvals cannot call it.

## The maintainer's words (2026-12-10)

- The card for address, email and so on must look nicer, and nothing is blurred: the address is visible.
- After submitting, the Orbi continues by itself.
- Future purchases fill in the saved data automatically.
- A card in the chat where the card details are typed in, instead of opening the screen (the screen is not visible anyway).
- No approval card for buying: typing in the card details is the approval.
- The whole purchase flow must run smoothly.
- The Orbi shows every kind of card for any data and uses cards by itself (for example a parcel card for a parcel that was not ordered through OrbitBot); many results appear together in one message.

## Decision

1. A purchase shows one server-built pay card (`payCard`): shop with domain, items, total, delivery address in plain text, expiry. Submitting it with card details, or confirming a saved card, approves exactly this order and amount. There is no separate `order:` approval card. Words in the chat still never approve money.
2. The card details go straight from the card to the server, stay in memory only and never reach the database, logs, steps, chat, the Orbi's context or a process argument. The CVC is never stored; new vault cards keep no CVC. Existing stored CVCs are not deleted by this change. (Replaced by the amendment of 2026-12-11 below, and in force again since 0.5.12.)
3. The server enters the details into the Orbi's browser itself (path B), with the Orbi paused, the page origin equal to the order's shop, the page total equal to the order total, one click only, and the fields cleared if the page stays. If any check fails (unknown fields, foreign iframe, 3-D Secure, CAPTCHA, local server), the card falls back to "Bitte selbst bezahlen" with the live screen.
4. Address and contact entries are visible in the app and readable by the Orbi so it can fill them in; payment cards, logins and notes stay masked. The default address is used for later purchases without asking.
5. After an address or payment card is saved from a purchase, the server wakes the Orbi with the result.
6. Card types accept data from any source (mail, web, conversation); list cards (products, hotels, places) show all results in one message as a grid.

## Amendment 2026-12-11 (maintainer)

**Its rules for the security code (the first, fourth and last point) no longer apply since 0.5.12, see [above](#change-for-0512): no code is stored or used from the vault.** The points about the last-used card and another address still hold.

The maintainer wants a saved card to work without typing anything: "prüfnummer auch speichern also dann braucht man die eine karte nicht mehr". This replaces D2's "The CVC is never stored":

- A card the pay card saves keeps its CVC, encrypted in the vault like every other value. It is saved only when the payment did not end declined, failed, cancelled, expired or with a new price, so a refused card or a mistyped CVC is never kept. "Karte merken" is on by default. A card saved before has no CVC; the pay card asks for it once and adds it to the entry.
- The pay card offers the last-used card first. Its card and address rows unfold into the list of every saved entry plus "Neue Karte" or "Neue Adresse".
- The Orbi has already typed the address into the shop, so picking another address, or typing a new one right in the pay card, cancels the order. The server saves the address, makes it the default and wakes the Orbi to check out again with it.
- The CVC is not added to the mask list: 3 or 4 digits would blank out prices and years in every message. It still never reaches the chat, a log or the Orbi.
- Side effect: a routine grant (ADR 30) with a card that has a CVC now pays shops that ask for one, instead of falling back to the pay card.

## Amendment 2026-12-27

A different delivery address is for that one purchase. This replaces "makes it the default" above:

- An address picked or typed in the pay card, or entered in the form of a purchase, leaves the default address as it is. It becomes the default only when the user turns on "Auch für spätere Käufe nehmen". The user's own first address still is the default; the address of a first present is not.
- The pay card always shows the address of its order. When the address changes after that (the Orbi orders the same thing again with another one, the user picks another one or edits the entry in the vault), the old pay card closes and only a new one, with a new yes, can be paid.

## Amendment 2026-12-22 (maintainer)

The maintainer wants to take over the screen only in the rarest cases ("Normal muss er es immer einfügen können"). This changes D3:

- Card fields in a frame of another company no longer lead to the live screen when that company is a known payment provider (the list `PROVIDERS` in `shop/pay_own.rs`) or the shop itself. Any other foreign frame still never gets the card.
- The server fills the Orbi's own browser also when a recipe exists but does not cover the checkout page.
- Every field is written like typing and read back. Only when all of them hold their value, the total still fits and the button is ready does the order count as `paying`; then one click, never repeated.
- A page that only mentions 3-D Secure or a banking app is a normal checkout. A page or frame of the bank that asks for something, a CAPTCHA, a total or a button that cannot be read safely still go to the live screen, and card fields the server filled are cleared after the user is done.
- Card values are covered with dots before they are typed, so the live screen and screenshots never show them. The sandbox browser has a policy against saving cards, addresses and passwords, so a payment leaves nothing in the Orbi's profile.

Logins from the vault use the same engine (`browser_form.rs`).
