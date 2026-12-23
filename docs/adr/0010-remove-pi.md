# 10. Remove the Pi harness

Date: 2026-11-30 · Status: accepted · Decided by: the maintainer

## Context

Pi was added with the first adapters ([ADR 5](0005-milestone-1-sources.md)). It was kept
only as the repeatable test harness: no real-account run, no pre-tool hook (approvals
relied on the prompt rule and `botctl approve`), and since the full app audit it was
neither installed in the sandbox nor offered in the settings.

## Decision

- Pi is removed completely: the adapter, the harness lists and name maps, the UI entries,
  the logo and colour, the OpenRouter key and provider entry, the sandbox image install
  steps, the credential seeding and the documentation.
- The supported harnesses are Claude Code, Codex, Cursor and Antigravity. All four enforce
  approvals through a pre-tool hook.
- Tests that used Pi as the fake harness use a fake of an existing adapter instead.
  No test coverage is dropped.

## Consequences

- Older notes (step 1, step 2 decisions,
  step 1 report) still mention Pi as it was at the time. This record
  supersedes them.
- A one-time database migration moves every stored Orbi that still names `pi` to Claude Code.
  `DEFAULT_HARNESS=pi` in an old `.env` logs a warning and uses Claude Code.
- Test servers use a fake Claude Code (`crates/server/tests/fixtures/fake_claude.sh`) and a fake
  Codex (`fake_codex.sh`, for the model list) instead of the old fake Pi.
