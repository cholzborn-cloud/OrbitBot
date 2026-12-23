# 11. No default user name

Date: 2026-11-30 · Status: accepted · Decided by: the maintainer

## Context

The server shipped the maintainer's first name as the default `USER_NAME`, and Orbit's prompt wording
named it directly. Every installation therefore called its user by the maintainer's name.

## Decision

- There is no default name: `USER_NAME` is empty in `.env.example` and in the code.
- Every use of the maintainer's first name in text the server generates and in `share/prompts/` is a placeholder
  (`{{USER}}`, `{{USER_AKK}}`, `{{USER_DAT}}`, `{{USER_GEN}}`, one per German case), filled by
  `prompt.rs` with the configured name (`settings.name`, else `USER_NAME`). The wording change is
  recorded in `share/prompts/SOURCES.md`; the placeholders are listed in `share/prompts/README.md`.
- Without a configured name the prompts say "der Nutzer" and the UI shows nothing
  name-specific.
- Docs and code comments write "the user", not a first name
  ([CONTRIBUTING](../../.github/CONTRIBUTING.md#naming)).

## Consequences

- This changes the 1:1 adoption of Orbit's prompt wording ([ADR 5](0005-milestone-1-sources.md))
  in this one respect.
- Dated records that quote the maintainer by name (decision tables, step reports) keep it:
  they record who decided what.
