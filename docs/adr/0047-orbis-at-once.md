# 47. The user chooses how many Orbis work at once

Date: 2026-12-27 · Status: draft (waits for the maintainer) · Amends [ADR 6](0006-docker-sandbox-per-orbi.md)

## Context

Only `MAX_CONCURRENT_RUNS` in the server's environment file set how many Orbis work at the same time (default 2), read once
at the start. The maintainer wants to choose it in the app, with a recommendation and without an upper bound.

## Decision

- **The number in the app wins** (`maxConcurrentRuns`, **Settings → General**). `null`, the default and the state after
  "reset settings", means `MAX_CONCURRENT_RUNS`. An update therefore changes nothing by itself.
- **It counts at once, without a restart.** Raising it starts waiting turns. Lowering it stops nothing: fewer start until
  the number is reached.
- **The recommendation comes from the computer the Orbis run on**, not from the one that shows the page: the smaller of
  what its cores and its memory have room for, with the share one sandbox gets (`SANDBOX_CPUS`, `SANDBOX_MEMORY`). 1 GiB
  stays free for the system, 4 GiB directly on a Mac somebody works on. At least one.
- **No upper bound.** Above twice the recommendation the app warns and saves the number all the same.
- When that computer does not answer within five seconds, there is no recommendation and no warning.

## Consequences

- Somebody can choose more than the computer carries. It gets slow and work may fail; the warning says so.
- Later changes of `MAX_CONCURRENT_RUNS` have no effect while a number is chosen in the app.
- The recommendation knows nothing about the limits of the AI account, which more Orbis use up faster.
