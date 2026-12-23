# 12. No "always allow" for risky reasons

Date: 2026-11-30 · Status: accepted, amended by [ADR 16](0016-one-approval-per-request.md) · Decided by: the maintainer

## Context

An approval card offered "Immer erlauben" for every reason, and the rule form could create
an allow rule for any reason. One click could permanently switch off the card for spending
money or permanent deletion. The maintainer's words: "Immer erlauben soll für Geld und so gar
nicht mehr erlaubt werden."

## Decision

- For these reasons an allow rule can no longer exist: money (`geld`), permanent deletion
  (`loeschen`), a message in the user's name (`nachricht`), publishing (`veroeffentlichen`)
  and account or security settings (`system`). Ask rules stay possible for every reason.
- The server decides: `POST /api/approval-rules` with `mode:"allow"` for one of these reasons
  answers `400` with code `allow_rule_not_possible`. Approval JSON and cards carry
  `alwaysAllow` (false for these reasons); the UI offers no "Immer erlauben" on the card and
  only "Zuerst fragen" in the rule form (`NEVER_ALLOW` in `core/models.js`).
- A one-time database migration deletes the allow rules that already exist for these
  reasons, and the runtime ignores any that remain. "Zuerst fragen" rules are never touched.
- Other reasons (`geheimnis`, `dauerhaft`) can still be always-allowed.

## Consequences

- Every such action asks again each time, also in background work (the card expires as
  before and counts as denied).
  - Superseded 2026-12-10: ordinary cards, background ones included, no longer expire; only
    money cards (`order:`, `grant:`) still run out after 15 minutes. See
    [Architecture: Approvals](../architecture.md#approvals).
- This tightens the rules ported from Orbit ([ADR 5](0005-milestone-1-sources.md)): the
  reasons stay the same, only the saved shortcut is gone for the five above.
- Added 2026-12-03: a plugin call that is not a read or a calculation and carries an amount
  counts as money, whatever its name says.
- Added 2026-12-09: a routine may pay without a card only through a purchase grant that the user approved once
  ([ADR 30](0030-routines-buy-within-limits.md)). Everywhere else this ADR stands.
- Added 2026-12-21: approval modes per Orbi ([ADR 33](0033-approval-modes.md)). In "Auto" and "Alles erlauben" the four reasons other than money can pass without a card; there is still no "always allow" rule for them.
