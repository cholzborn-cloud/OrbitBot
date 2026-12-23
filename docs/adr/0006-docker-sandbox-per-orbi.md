# 6. One Docker sandbox per Orbi

Date: 2026-11-23 · Status: accepted · Decided by: the maintainer

## Context

Step 1 requires filesystem, workspace and browser isolation between Orbis on one
Hostinger VPS. The server, SQLite and queues must remain on the host. Docker is
already available on the test VPS and can be called as a CLI without another Rust
runtime dependency.

## Decision

- `COMPUTER=docker` creates one long-lived container named `orbitbot-<orbi-id>`.
  A run uses `docker exec`; no container or state is shared between Orbis.
- Only that Orbi's `DATA_DIR/bots/<id>` directory, its fixed `MEMORY.md` mount, the
  read-only prompt library, generated per-container passwd/group files and the Orbi
  API Unix socket are mounted. Step 3 replaced the shared `USER.md` mount with a
  private per-run copy inside the Orbi directory; the server merges it into the
  canonical shared file after the run. The server never follows links inside the
  Orbi's writable directory. The canonical shared file, SQLite database, other Orbi
  directories and `/etc/orbitbot/orbitbot.env` are not mounted. The API socket accepts
  only the existing per-run bearer token.
- The container root is read-only. Writable state is the Orbi's own mount and a
  bounded tmpfs. Capabilities are dropped, `no-new-privileges` is set, and PID,
  CPU and memory limits apply. Containers have outbound network access for model
  APIs and the browser but publish no ports.
- Harness credentials are copied from the service account only when a sandbox's
  corresponding state is first absent. Each sandbox can then refresh and persist
  its own state. Re-login happens inside that sandbox; copying never overwrites
  newer sandbox credentials.
- `MAX_CONCURRENT_RUNS` limits harness runs across all Orbis. Per-Orbi FIFO order
  is unchanged and excess messages stay queued. `SANDBOX_CPUS` and
  `SANDBOX_MEMORY` limit each container.
- Stopping writes a per-Orbi start barrier and stops its container, which kills
  the complete process tree including browsers. The next run starts the same
  container again. Startup checks this barrier to close the stop/start race.
- Creation is lazy before the first run and also works for existing Orbis. A new
  image or API socket causes recreation with the same per-Orbi data. Deletion
  force-removes only the managed container and that Orbi's data directory.
- SSH remains supported for a separate computer. Memory is copied to the remote
  computer before a run and copied back afterwards. Each run has its own reverse
  Unix-socket tunnel and a remote process group that stop, timeout and shutdown
  terminate.

## Consequences

- The server service account needs Docker access. Docker control is
  host-root-equivalent, so the service account and host remain trusted; harnesses
  inside containers do not receive the Docker socket.
- A harness account used by multiple Orbis must permit concurrent sessions and
  independently refreshed credentials. Provider account limits still apply.
- Local development keeps `COMPUTER=local` and the existing weaker isolation.
  Docker is the supported single-VPS deployment; SSH remains the separate-host
  option, not the per-Orbi sandbox boundary.
