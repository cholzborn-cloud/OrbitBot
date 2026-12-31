# Architecture

OrbitBot is one Rust service, `orbitbotd`, plus the `botctl` CLI the Orbis use.
Both live in `crates/server`. The structure follows
[superbot](https://github.com/davidondrej/superbot) (MIT); see
[ADR 5](adr/0005-milestone-1-sources.md).

```text
Browser ── HTTP + SSE ── orbitbotd ── SQLite (DATA_DIR/orbitbot.sqlite)
                            │
                            ├── runner: one FIFO queue per Orbi, global run cap
                            │     └── Computer (local, mac, docker or ssh)
                            │           └── harness CLI ── botctl ── /api/orbi/*
                            ├── one Docker sandbox per Orbi on the server (VPS or private VM),
                            │   or one macOS sandbox per run straight on the Mac
                            ├── cron: routines, check-ins with an occasion, order and grant expiry
                            ├── routine webhooks and optional local speech input
                            └── approvals.rs ── crates/approvals (Orbit's rules)
```

## Modules (`crates/server/src`)

- `main.rs`: environment settings (and `./.env`), auth, TCP and Unix-socket routes,
  routine webhooks and the bundled web UI.
- `db.rs`: SQLite storage for Orbis, direct and group messages, routines and their
  run records, approvals and rules, and per-Orbi work-log entries.
- `mission/`: the Auftrag (step 6): types, state machine, SQLite store with an append-only
  event log, done gate, answer-contract parser and plain status texts.
  `botctl plan`, `step` and `finish` reach it through `mission_api.rs` and `mission_run.rs`.
  A plan or a plain `ask` opens a mission. The chat shows its progress in messages
  (see [Missions in the app](#missions-in-the-app)). A silent answer to a step-bound delegation wakes the asker once
  ([ADR 14](adr/0014-durable-delegations.md)).
- `runner.rs`: queues, global concurrency, runs, visible replies and cards,
  handoff waits, provider limits, memory merges and restart recovery.
  Long tasks have no default time limit. A revisioned SQLite task note (`goal/done/next`)
  drives continuation after context limits, pause or restart without replaying the original
  request. `botctl task note` updates the live status; stop and pause remain available.
  Parts of it live in child modules next to it, which share its private state:
  - `approval_cards.rs`: approval cards: what needs none, asking, deciding and expiring.
  - `batch_flow.rs`: the batch card (ADR 34): showing, the click, using an item once and ending it.
    Storage is `approval_batch.rs`, the routes are `batch_api.rs`.
  - `delegation.rs`: delegations (`botctl ask`): asking, limits, the answer, cancelling and the sweep.
  - `chat_run.rs` and `group_voice.rs` apply the reply limits in `chat/budget.rs`.
  - `group_run.rs` handles group dispatch, rounds, turn prompts, attachments and stop.
  - `mission_hold.rs`: the waiting statuses of missions and the server's answers to status questions.
  - `mac_wait.rs`: Orbis that wait for the Mac, the 10-second watcher that wakes them, and the lease
    on the Mac UI (see "Missions in the app").
  - `mission_run.rs`: missions in runs: the open mission of a chat (at most one), `plan`, `step` and
    `finish`, the minimal mission that a plain `botctl ask` links to quietly (no frame, no step key, no wake), the plan block in each turn
    prompt, the task note written from the plan, links from delegations to steps and the closing
    check at the end of a turn.
- `mission_api.rs`: the `/api/orbi/mission*` routes (plan, steps, finish) with German error texts
  for the Orbi, and the user route `/api/missions` (needs `chat`); the store calls are short and synchronous.
- `adapters/`: one file per harness. An adapter builds the command line, discovers
  models and maps JSON lines to events. A new adapter is one file plus `NAMES`/`get` in
  `mod.rs`; the harness also needs the other places listed in
  [Adding a harness](#adding-a-harness).
- `computer.rs`: builds every harness command. `local` runs in `WORKSPACE_DIR`.
  `ssh://user@host[:port]` uses `ssh -o BatchMode=yes` and `COMPUTER_WORKSPACE`.
  `docker` delegates to `sandbox.rs`.
- `sandbox.rs`: creates, recreates, starts, stops, resets and deletes one managed
  Docker container per Orbi. Docker is a CLI, not a Rust dependency.
- `group.rs`: group membership limits, mention/reply routing, the reaction limits
  (`MAX_REACTIONS`, `MAX_CHAIN`) and the order in which members react ([ADR 20](adr/0020-group-conversations.md)).
- `skills.rs`: the shared file-backed skill library.
- `prompt.rs`: system prompt = identity + `share/prompts/CORE.md` (re-read on modification,
  with a built-in fallback) + memory + team + skill summaries. The user's name comes from
  the settings or `USER_NAME` and fills the `{{USER}}` placeholders in the prompts and every generated text;
  with no name set it is "der Nutzer" ([ADR 11](adr/0011-no-default-name.md)). Turn prompts start
  with the wake label (`[first run]`, `[routine]`, `[check-in]`, `[agent]`, `[group]`,
  `[task done]`, `[event]`) and current time because Codex fixes instructions per
  session. The server's own lines follow under the time, always before text from outside. Your own instructions come
  with the turn, too, when they changed in a running Codex session.
- `cron.rs`: five-field cron with an optional `CRON_TZ`, one-time schedules, next-run previews,
  catch-up and routine run records.
- `routine/`: what a routine can do beyond its schedule ([ADR 39](adr/0039-routines-that-look-first.md)): when it reports
  (`report.rs`), a model of its own (`model.rs`), the script that looks first (`check.rs`) and handing the result on to
  up to three Orbis (`chain.rs`).
- `memory_care.rs`: the nightly tidying of the memory files ([ADR 41](adr/0041-memory-upkeep.md)).
- `nudge.rs`: "Proaktiv" ([ADR 40](adr/0040-nudges-instead-of-check-ins.md)). Looks for an occasion in the server's own
  database, without a model, and wakes the primary Orbi with `[check-in]` only when there is a new one. The
  table `nudges` remembers which occasion had its run. `may` and `Db::in_nudge` hold such a turn, and what it hands
  on, to looking, asking and reminding.
- `login.rs`: who may use the user routes: the login key and its proof for the Mac app, `AUTH_PASSWORD`, the limit for
  wrong passwords and the page a window without a login sees ([ADR 35](adr/0035-orbitbot-is-the-users.md)).
- `operate.rs` with `operate/`: fast computer use on the Mac ([ADR 36](adr/0036-fast-computer-use.md)). `batch.rs` runs
  the steps of `botctl mac steps`, one driver call each, and has `approvals::ui_step` judge the real element before
  every step. `operator.rs` and `model.rs` let a small model without tools propose such steps for `botctl mac operate`;
  when it gets stuck, the answer is a `handover` and the waiting Orbi goes on itself. `ledger.rs` keeps what began and
  finished (never typed text), `seen.rs` the last look at a window, so single `mac ui` calls are judged by the real
  label too.
- `approvals.rs`: the only bridge to `crates/approvals`. Other modules import it as
  `crate::approvals`, never `orbitbot_approvals` directly.

## Adding a harness

An adapter file is not enough. Besides `adapters/<name>.rs` and its entry in `NAMES` and `get`
(`adapters/mod.rs`), check these places, which know harness names:

1. `auth.rs`: login command, credential files, display name and the login check.
2. `vault.rs`: API key names for the harness (key specs).
3. `share/deploy/sandbox/Dockerfile` and `share/deploy/install-computer.sh`: install the
   program into the sandbox or the computer.
4. `crates/approvals`: tool names the harness reports, if they differ.
5. Web UI: the name maps and orders in `chat.js`, `login.js`, `orbis.js`, `settings.js` and
   `onboarding.js`, the logo in `core/icons.js` and the provider colour in `core/tokens.css`.
6. [api.md](api.md) (harness list) and `.env.example` (`DEFAULT_HARNESS`).
7. Tests: a fake of the program in `crates/server/tests/fixtures/` (`fake_claude.sh` is a fake
   Claude Code that prints stream-json; `fake_codex.sh` only answers the model list). The old
   fake Pi is gone with [ADR 10](adr/0010-remove-pi.md).

## Runs and visible replies

Each run gets a fresh token (`ORBITBOT_TOKEN`) and `ORBITBOT_URL`. The token only
opens `/api/orbi/*`; it cannot call user routes or decide approvals through another
API. Each Orbi runs its queue in order. Direct, group and delegated turns all count
towards one limit on runs at once: the number chosen under **Settings → General**, else
`MAX_CONCURRENT_RUNS` (`run_limit.rs`). Raising it starts waiting turns at once; lowering it
stops nothing and starts nothing until fewer turns run than the new number (a turn on a lent
slot still starts, its place is counted already). Each group member needs its own slot. A worker waiting
for an answer to `botctl ask`, a handoff or an approval can release its slot so other
work can start even with a limit of one. An ask to a free Orbi lends the slot straight to
that Orbi's turns, ahead of the line. Before resuming the worker gets a slot back ahead of
the line; after 10 seconds without one it goes on above the limit until the next turn ends
(`run_slots.rs`). If the worker's turn ends before its wait does, whichever of the two ends
second settles the slot, so none is counted twice or lost. A typed "Stopp" saves the stop under
`chat_ops` and ends the computer run in the background; the Orbi starts no new turn until that
is done or 30 seconds have passed (then the run is still ended in the background).
`RUN_TIMEOUT_MINUTES` (default 0 = none) continues a timed-out task at most three times.

`chat_ops` serializes user sends and chat clears. SQLite stores an optional `clientId`
and a fingerprint of the send's content (`id.fingerprint` in `client_id`) with the user
message before dispatch, in the same write as any card the message answers. Retrying that
key in the same chat returns the stored message, including after a restart, and queues it
if its turn never started. The same key with other content returns `409`. A file can be sent with `text:""`.
Active or queued turns, open plans and open handoffs block a clear, including paused work; what is
left of an ended plain ask is cancelled with it. Direct
chats also check Mac waits, takeover, reset and deletion. Clearing removes the messages
and resets the direct session or the group's per-member sessions in one transaction.
A direct clear also resets unread state and the task note. The server publishes
`messagesCleared` only after commit. See [chat routes](api.md#chat-additions-reactions-and-search).

Plain harness text is internal. `botctl say` posts messages and `botctl show` adds
structured results. Questions, human handoffs and approvals use interactive cards.
If a turn started by the user (direct, group or first run) ends without anything visible, its final text
is used once as a fallback. A routine, an event or a delegation's answer should report with
`botctl say`, too; if it said nothing and its request has no answer yet, its final text is
posted once. Background turns can end silently: without a text, or with one that only says that
there is nothing new. A check-in never posts its final text.

The server allows at most four ordinary interim messages per request, including
continuations. Group requests count each member separately. Files and direct-chat
failure notices can still get through. `botctl say --final` marks a result. A text
correction can replace that Orbi's final message until the user writes again.
See [ADR 23](adr/0023-chat-as-messages.md) and the [API](api.md#groups-and-shared-skills).

Before each run the server copies the prompt library with the user's name filled in to
`DATA_DIR/prompts`; that copy is what Docker mounts and SSH computers receive. `PROMPTS_DIR`
stays the source.

A stop request signals the active process and drops queued turns. Its JSON response
reports whether a run was signalled and how many turns were dropped. The chat
confirmation is emitted only after the harness has exited. On SIGTERM/SIGINT the
server stops active computers and waits up to 80 seconds for every run to finish;
the supplied systemd unit allows 90 seconds before forcing the service to stop.
On restart `recover` restores queued work and resumes interrupted tasks from their
saved next step. Without a note, an interrupted direct text request with no outstanding
delegation continues in the background. Interrupted group, routine, file and
delegation turns keep their original IDs and receive a reminder to check what
was already done. They resume at most once (`resume:<id>` in `meta`). One cut off again is
reported and its routine run or delegation fails. A resumed turn inherits no permission of
its request: earlier cards and the user's words no longer waive a card, only standing rules
do. Explicit stops are persisted before the worker exits, the stop mark
of a group discussion before its turn, so a stopped discussion never goes on. This covers the
running turn of a stop and the turn of a cancelled delegation as well. A turn starts only with a
conditional write (`start_turn`: still `queued`, or `running` when resumed, and not of a stopped
discussion), so a stale copy of a finished or stopped turn never runs. A turn counts as in
flight from leaving the queue until its final status: the shutdown waits for it, and a retry
(`queue_if_lost`) checks queue, in-flight turn and stored status under one state lock. A
resumed turn never buys on a purchase grant. The pause of an
Orbi (`POST /api/bots/:id/pause`, also a screen takeover) is kept only in memory: after a restart
the Orbi is no longer paused, and its queued turns and the continuation the pause left run on.
Only work the user stopped stays stopped (maintainer decision). A pause that meets a turn between the queue and
its program puts it back unchanged (`put_back`), so it runs once, as new work, when the Orbi goes on. A pause and a usage limit put a
turn that a continuation cannot quote back into the queue as it is; a routine run stays open until
the turn that carries it ends. A paused routine that runs on never buys on a grant. Paused routines, mail triggers
and the Mac app's pause of Mac access are stored and stay paused. `recover`
also closes the run of every routine discussion whose turns all ended. Starting a group
discussion (a message, the introductions, a routine) and stopping the group share one
lock, so a stop covers either all first turns or none.

## Delegations between Orbis

`botctl ask` creates a durable `delegations` row ([ADR 14](adr/0014-durable-delegations.md)):
who asked whom, from which chat (direct or group), its place in the task (`parent_id`,
`root_id`, `depth`), the brief, the status and the reply. Every delegation ends exactly once
(`answered`, `failed`, `cancelled`, `expired`) through one atomic state change, and reaches the
asker exactly once (`delivered_at`, claimed in the same transaction as the `[task done]` turn).

- **Short path:** for a free Orbi, `botctl ask` releases the asker's slot while waiting
  up to `ASK_WAIT_SECS` (default 90 s, at most 110 s: Claude Code kills a
  shell command after 120 s; Codex, Cursor and Antigravity move a long command to the background
  instead of killing it).
- **Otherwise asynchronous:** a busy Orbi, a loop back into the chain or a longer job returns
  "Läuft als Übergabe #N" at once; the answer arrives later as one `[task done]` turn, in the
  group the question came from if there was one. While the asker is still in the turn that
  asked, the answer waits for the end of that turn or for `botctl ask --status N`.
- **Idempotent:** the same `botctl ask` in the same turn (turn id plus SHA-1 of the brief) finds
  the same delegation, so a retried command never starts a second turn.
- **Lifecycle:** stop, deletion and pause of the asked Orbi end its delegations and tell the
  askers; a stop of the asker cancels what it handed on for the stopped job (`StopScope`) with
  everything below, stops only the turns that work on it and leaves older handoffs alone. `recover` resumes queued and interrupted turns after a restart and
  delivers what was finished. The scheduler tick expires delegations
  past `DELEGATION_DEADLINE_MINUTES` that nobody works on and delivers anything left over.
- **Answers:** the asked Orbi's final text, else what it sent with `botctl say` (which goes into
  the answer during an `[agent]` turn); empty or "(Keine Antwort.)" closes without waking the
  asker; errors arrive as failures with their reason.
- **Limits:** chains at most 4 deep, a pair of Orbis at most 6 asks per root task
  (`409 delegation_limit`).
- **Long tasks:** the asker's task note stays while its delegations are open. `note_order:<id>` in
  `meta` names the order it belongs to: a turn of another order that is cut off goes on from its own
  words, not from this note (`note_of_turn`). Work on a
  delegation has its own note (`delegation_notes`) and its own harness session per Orbi
  (`peer_session_id`), so it neither overwrites nor grows the Orbi's own task.

## Missions in the app

The chat shows progress and results as messages ([ADR 23](adr/0023-chat-as-messages.md)).
An expandable line shows a delegation between Orbis. The server resends the same `sent`
message in a direct chat or `handoff` row in a group as its state changes. An approval
needed by the other Orbi stays in its direct chat, linked from that line. The UI no
longer draws a live mission card or a separate report card.

- **One write path, live push.** Every mission write in `mission_run.rs` and `delegation.rs` goes
  through `App::mission_write`. After a successful write it sends the SSE event `mission`: the full
  `MissionView` (including `card`, `lanes` and `report`) and `changed` (`{from,to}`) when the status moved.
  `core/missions.js` stores these snapshots for notifications and reloads them after a `resync`.
- **Report at the end of the owner's turn.** `botctl finish` returns at once, so the Orbi's closing
  words come after it. The report is therefore saved at the end of the owner's turn
  (`mission_after_turn`), also when that turn did not end well. It is saved once
  in `missions.report_at` and `report_text`. After a restart, a done or failed mission with a plan
  that ended more than 10 minutes ago gets a missing report without text. Plain asks and cancelled
  missions have no report.
- **Waiting statuses by reconcile.** `reconcile_mission_hold` looks at the open missions of an Orbi that
  are running, `waiting_user`, `waiting_mac` or `paused_limit` and sets the status they should have: `waiting_user`
  during a takeover, a pending approval of a turn the user started (with a waiting Orbi) or a handoff
  wait; `waiting_mac` while the Orbi waits for the Mac (below); `paused_limit` during a provider limit;
  else `running`. It is idempotent and runs wherever such a
  hold starts or ends (approval cards and their decision, takeover start and end, handoff wait, limit,
  the start of every turn, server start, and before a mission is closed). It never touches planning
  or verifying.
- **A message cuts the turn.** A user's message while the Orbi works ends the running turn (`STEERED` in `runner.rs`,
  the browser stays open), runs first and resumes the same session; `cut_note` tells the Orbi what it was doing, so it answers and
  goes on. Other work (a routine, a job for another Orbi, another chat) goes back into the queue and runs on afterwards.
  The server writes no ready-made answers in the Orbi's name; what it has to say itself is a small card ([ADR 23](adr/0023-chat-as-messages.md)).
- **Finish reminder.** At the end of a turn, `mission_after_turn` checks an open own plan in the direct
  chat. If the Orbi waits for nothing (no open delegation, no open question or handoff card since the
  plan began, the next open step is not the user's, no queued turn that looks at this plan again), the server queues one event that starts with
  `[Auftrag offen]` and names what is missing, also when only `botctl finish` is missing. It is skipped
  after an `[agent]` turn for another Orbi and after a status question. At most 2 per mission, the
  second only after step progress. SQLite stores the count and time of the last reminder.
  `recover` restores both for open missions. The event carries
  `continues` (the order) and `finishCheck`; it is a reminder, not a new approval
  ([ADR 16](adr/0016-one-approval-per-request.md)). In a group, when a round goes quiet, the owner of
  the open planned group mission gets a `finish` turn under the same cap, also not while the next open step is the user's ([ADR 20](adr/0020-group-conversations.md)).
- **Proof files.** `botctl step done --file|--screenshot` checks locally that the path exists, is a
  file and is not empty before the API call; otherwise it fails and the step stays open. The server
  does no file check, so there is nothing to undo.
- **Mac wait.** When `need_mac` fails in a turn for the user (direct chat), `wait_for_mac` remembers the
  Orbi, request and start time in SQLite and `mac_waiters`. The mission goes `waiting_mac`. A watcher checks every 10 seconds
  while there are waiters; once the Mac is connected it queues one event ("Der Mac ist wieder
  verbunden …") and forgets the waiter. Each request can wake at most twice. Newer user messages
  end the wait immediately. The wait expires after a day, and the chat says so. A Mac that leaves while a card is open or
  whose access is paused counts as away, too. When a request ends (Stop, a broken tunnel), the server closes its
  connection and the bridge ends the command; `mac steps` finishes the step it is in and starts no other. A restart restores pending waits and drops stale ones
  ([ADR 9](adr/0009-orbi-controls-the-mac.md)).
- **Mac UI lease.** Only `botctl mac ui` tool calls, `mac steps` and `mac operate` need the screen. `mac_ui_lease` holds the Orbi of the
  last call and its time. Another Orbi within 60 seconds gets `409 mac_busy`; the holder renews it.
  `describe`, `run`, `pull` and `push` ignore it. The bridge is unchanged.
- **One card per draft.** `outbound::create_draft` marks an older draft card of the same Orbi `replaced`
  when the new draft has the same real recipients (never the placeholder), channel and delivery tool, the
  same non-empty subject (without a subject: only a card of the same turn), and the older one is
  unsent and was not edited (`card.edited` is set by a `PATCH` that changes something). The card is hidden
  and sending it answers `409`.
- **Notices.** No "Braucht dich" strip and no "Aufträge" row in the sidebar: the maintainer did not
  want them (2026-12-07). In the Mac app `core/mission-notice.js` turns an event with `changed`
  into a notification with the existing preferences (done or failed: direct or group; a wait for the user announces nothing, the approval card that causes it already does),
  once per `id:lastEventId`. In a direct chat the notice waits for the end of the Orbi's turn and is dropped when its answer was announced, so one finished Auftrag is one notification. Nothing is announced after a `resync`. The web shows no notice.

## Provider limits

Adapters report usage and rate limits as `AgentEvent::Limit { retry_at }` through one shared
parser (`adapters::failure`), never as errors or as the end of the context window. The runner
holds that Orbi's queue until `retry_at` (else 15, 30, then 60 minutes), shows "Limit erreicht,
geht um HH:MM weiter" as a normal bubble, queues a continuation from the task note (or the
original request with "repeat nothing that is done"), keeps open delegations open and tells their
askers once. SQLite stores the deadline. On restart the runner restores unexpired holds
and schedules the queue to resume at the original time.

## API contract details

Full routes and shapes are in [api.md](api.md). Three rules cross all routes:

- **Errors:** every error is JSON `{error, code}` (`src/error.rs`, `ApiError`). `error` is the
  human text, `code` a stable snake_case name the UIs map to their own wording. Failures of a
  plugin, Composio or the network are `502` (`504` for a timeout), not `400`. The code list
  and the status table are in api.md "Errors".
- **Live stream:** `GET /api/events` events carry an `id`. After a dropped connection the
  browser sends `Last-Event-ID` and the server replays up to the last 500 events, or sends
  `{"type":"resync"}` when it cannot (too old or another server start); then the UI reloads its state.
- **Bot view:** the Orbi carries its long-task note as `task` (the separate `GET /api/bots/:id/task`
  route is gone) and `takeover`, true while a person controls its computer. Group chats page
  their history like direct chats (`?before=<id>&limit=`) and keep an `unread` count.

Webhooks: a routine's `POST /hooks/routines/:id` allows ten wrong keys per minute, then answers `429` to every wrong one. The right key is compared first, so guessing never shuts out the real caller.

## Orbis, primary role and groups

The primary role is optional and transferable. Setup makes the first Orbi primary;
zero Orbis and deleting the primary through the user's API are valid. Transferring an
occupied primary role requires `confirm: true`. Every new Orbi gets a first-run wake
to introduce itself and ask 2–3 tailored question cards.

Every Orbi can create, edit and delete other Orbis
through `botctl orbi`. Updates and deletion use the profile `version` for optimistic
concurrency. `botctl orbi` never changes or deletes the calling Orbi; its own name, color, role,
model and pace go through `botctl app PATCH /bots/<own id>`, without a card (in a relayed turn a new
name, job or program asks). No Orbi deletes itself or the primary, or decides who the primary is. Only the current primary receives the
`[check-in]` wake ("Proaktiv"): one on/off switch and no schedule. It comes only when the server finds an
occasion, between 08:00 and 21:00 server time, at most ten times a day and 45 minutes apart (an appointment is told about half an hour before; wake-ups only for
appointments have their own cap of four a day), and never while the
primary Orbi works, is paused or the user is in a conversation. Such a turn only looks, asks and notes one-time
reminders, in every approval mode (a positive list: `nudge::may`, `approvals::tool_only_looks`). The same holds for a
job it gives another Orbi, for the answer and for the reminder's run, also after a restart. A turn of the user is free
of it.

Creating a group or replacing its membership requires 2–6 distinct Orbis. Deleting
Orbis can leave a group empty. A new message then returns `409 group_empty`.
`@Name`, a name that opens a sentence with a colon or a comma after it (`group::called`) and
replies address specific members. Several members called by name in one message each do their
part; one that needs the result of another stays silent first and gets a `due` turn after it. A plain
message wakes everyone. Members can remain silent or talk to each other in chronological
order. Each speaker gets a visible bubble. A single addressed member becomes the voice,
otherwise the first speaker does. The voice can sum up once, with the lead as fallback.
A message to all gets one answer: when a member has given it, the next one that wants to answer gets `409 job_check`,
once (`App::answered_already`); sent again its text goes out. From that look until the text stands in the chat, one member of
a group answers at a time (`App::answers_alone`). This does not hold when the message asks every member
(`group::asks_everyone`) or wants several views (`group::wants_views`). The text held back stays with its turn
(`App::withhold`): the member's next turn is told that nobody saw it, and the server posts it when
nobody else answers or another member asks for it.
When nobody wrote anything, the lead has to answer; if it stays silent too, one more member is asked, then the
group says that it has no answer (`group::NOBODY`). A discussion that ended like that over an hour ago is not taken up
at a start.
The limits are two reactions per member (`MAX_REACTIONS`), 24 successive rounds
(`MAX_CHAIN`) and 48 individual turns (`MAX_TURNS`)
([ADR 20](adr/0020-group-conversations.md)). Members share the group's program, model and
effort and keep separate AI sessions per group. Questions, human handoffs and approval
cards stay in each Orbi's direct chat.
A routine aimed at a group starts such a discussion as background work
([ADR 21](adr/0021-group-routines.md)).

## Routines and skills

The editor uses device time. When the device and server zones differ, it sends one-time
runs as UTC instants and tags new recurring rules with the device zone. A recurring rule can prefix its five fields
with `CRON_TZ=<IANA zone>`. Without it, the server uses `TZ`; on the user's own Mac it follows the Mac's zone (`zone.rs`), and after
a change the schedules without a zone keep the one before. `cron.rs` reads zone
transitions with `zdump` and caches them without changing the process clock. It skips
missing minutes and runs a repeated minute only on its first occurrence. One-time
routines accept an RFC 3339 instant or `YYYY-MM-DD HH:MM` in server time. A scheduled
one-time run disables the routine. After downtime the scheduler catches up once by
default or records a skip with `catchUp: false`.

`queue_routine` stores the message and run record together. A group run stays open
until follow-up turns finish. “Jetzt ausführen” starts one manual background run,
preserves the schedule and cannot use a purchase grant. The history shows the latest
20 runs per routine. See [Routines and check-ins](api.md#routines-and-check-ins).

A routine can enable a per-routine bearer key for `POST /hooks/routines/:id`. An
optional JSON body is delivered as explicitly untrusted data. Routine-triggered
messages or publications still need approval; quotes and “always allow” rules do
not bypass that background safeguard. The Orbi's approval mode does: `auto` and `all` hold
in routines too.

Skills are shared files under `DATA_DIR/skills`, with a lowercase name, description
and instruction body. System prompts list names and descriptions; `botctl skill
<name>` loads the body on demand. The user's API adds, replaces, lists and deletes
skills.

## Memory, history and work log

Private memory is `DATA_DIR/bots/<id>/MEMORY.md`; the canonical shared memory is
`DATA_DIR/USER.md`. Every run receives its own `USER.md` copy inside its private
Orbi directory. Local and Docker harnesses edit that copy directly; SSH uploads it
and downloads it afterwards. After the run, a serialized line-wise three-way merge
combines its changes with edits other Orbis made meanwhile. The shared canonical
file is never mounted into a sandbox, so concurrent whole-file writes do not simply
overwrite one another. Independent line additions and removals are preserved. While a turn
runs, `DATA_DIR/USER.md.<bot id>.base` holds the text it began with: after a crash the next turn
merges what the Orbi had noted by then. Codex fixes its instructions per session, so a turn of a
running session names the file once when `USER.md` changed since. An Orbi's name and job come from
the database only, never from `MEMORY.md`.

The user's own text from Settings → Personalisierung ("Gemeinsame Anweisungen") lives in
`DATA_DIR/INSTRUCTIONS.md` (server only, never inside an Orbi folder, empty by default, at most
8000 characters). It is the last section of every Orbi's system prompt. `USER.md` stays the
Orbis' shared memory.

In a quiet night `memory_care.rs` tidies these files ([ADR 41](adr/0041-memory-upkeep.md)): the server
removes exact doubles itself and, in the work log, finished steps it has checked and a small model
agrees on. It keeps the removed entries for 30 days and writes only an unchanged file while its Orbi
rests.

Each finished run appends a dated entry with trigger, outcome and tool kinds to the
SQLite work log. The user can read it through the API and the Orbi through `botctl
log`. Direct-chat history is paginated with `before`/`limit` and searchable with
`q`; `botctl history` pages the same way for the Orbi.

`botctl history --search` is what an Orbi looks things up with (`chat_search.rs`, [ADR 50](adr/0050-quiet-summaries.md)):
messages, cards in words, its notes and both memory files. The prompt carries only the first 8 KB of each
memory file, without the work log. After an answer `compaction.rs` lets Claude Code sum up a long session
in the background; what lasts from it becomes notes in the work log (`note = 1`), which only this search shows.

With `BROWSER` on, `botctl browser …` runs `agent-browser` with a profile in the
Orbi's private folder.

Straight on a Mac (`mac_browser.rs`, ADR 38) Chrome runs in a sandbox of its own and without a window, started by the
server with the Orbi's first browser command. It opens no debugging port: the server holds its DevTools pipe and lets
`agent-browser` in on the first of the Orbi's ports, only with a token from `run/browser.json`. Chrome ends five minutes after
the last use when no run goes on (30 minutes when a login waits for a code or a tap on the user's phone), when the Orbi is
stopped and with the server.

## Plugins and custom MCP

`plugins.rs` uses Composio v3.1 over rustls. The Plugins page gets the whole catalogue in one
list, kept in `DATA_DIR/plugin-catalogue.json` (shown at once, then refreshed); the page draws only
the rows near the screen. A plugin's category comes from a list of well-known apps, then from
Composio's own categories, then from whole words of name and description, else "Weitere". The installation generates one random
`composio_user_id` in SQLite and the Composio key comes only from `composio.value` in the
vault. `PUT /api/setup/composio` checks a new key against Composio before storing it.
Account listing asks Composio only for that user id; an account that names another user is
dropped (Composio is phasing out `user_id` in responses, so a missing one is accepted).
Connect reuses an enabled auth config of the toolkit (Composio-managed first, then the
installation's own app) and only creates a managed one if none exists; services without
managed sign-in return a clear "needs its own app" error. The app opens the short-lived
link and polls the account status; a finished sign-in also updates the chat's connect card.
Cards and API responses never contain tokens. Disconnect validates ownership before
deletion. Every connected plugin is available to every Orbi; there is no per-Orbi list (a
migration drops the old `plugin_orbis` meta row). `COMPOSIO_API_URL` overrides the Composio base URL for tests
(https, or a loopback `http://127.0.0.1:` fake).

The daemon is also the MCP client for remote HTTPS servers and command servers. Remote
headers are stored as vault references, never values. Command servers run on the daemon
host and communicate over newline-delimited JSON-RPC; remote servers use HTTP JSON-RPC.
`botctl plugin list/search/tools/run/connect` is the harness-neutral surface. Ordinary
write tools need no approval, but ask-first rules can tighten any tool, also a calendar read. Money and permanent
deletion retain their categories. Slack/Teams posts and other outbound messages follow D1:
only an explicit current request sends, otherwise the stored plugin action becomes an
editable draft executed only by the user's click.

## Shared encrypted vault

`vault.rs` encrypts each complete value object with XChaCha20-Poly1305 and a fresh
24-byte nonce. SQLite stores only id, name, kind, timestamps, ciphertext and nonce. The
key comes from `ORBITBOT_VAULT_KEY` (32 bytes as hex/base64) or the generated mode-0600
`DATA_DIR/vault.key`; the existing data backup covers it. Entries are shared by all Orbis
and support logins, API keys, payment cards and notes.

The user API and Tresor page list metadata. The app's form endpoint returns addresses
and limited card details (holder, expiry and last four digits). Orbis can use visible
delivery addresses. Edits merge non-empty replacement fields server-side. There is no secret-value
API for the model: for `botctl secret run`, the daemon injects the value into a subprocess
on the selected local, Docker or SSH computer and masks its output. On Docker the value travels in the docker CLI's own environment (`docker exec --env NAME`, name only), never as an argument that `ps` shows; names the CLI or the host loader read themselves (`PATH`, `DOCKER_*`, `LD_*`, proxies …) are refused for secrets. `botctl browser login`
fills the existing agent-browser profile; `secret totp` returns only the current code.
Missing entries create secure form cards whose submitted values go directly to the vault,
never into message history. Vault values are replaced in chat, cards, live harness text,
status, errors and work logs.

## Approvals

Claude Code gets a `PreToolUse` hook (`botctl check-tool`) through `--settings`;
Codex gets it as `-c hooks.PreToolUse=…`. Cursor gets `preToolUse` and
`beforeShellExecution` entries in the workspace's `.cursor/hooks.json` (the headless CLI ignores
hooks from `--plugin-dir` plugins), Antigravity an `orbitbot-approval` `PreToolUse` entry in
`.agents/hooks.json` through a Node shim. Each run writes these files anew with OrbitBot's hooks alone;
what else was there stays beside them as `.bak`. These adapters fail closed: Claude Code and Codex would run a
tool whose hook ends with anything but exit code 2, so theirs is `botctl check-tool || exit 2`. A hook that
runs into its own timeout stops nothing in Claude Code. Codex runs without terminals
(`features.unified_exec_tty=false`), because what is typed into a running shell reaches no hook. Before a run
its own `features list` says whether it knows that switch (kept per program file); one that does not would not
start with it, so it runs without and the chat gets the same warning as for `WARNS_ONLY`.

An Orbi can write in its workspace and its home, so three things keep the hook on
(`adapters/guard.rs`). Before a run, `clean` takes `hooks`, `disableAllHooks` and settings that run a
command (`apiKeyHelper`, `statusLine` and the like) out of `.claude/settings*.json`, and sets a
`.codex/config.toml` or `.codex/hooks.json` with hooks aside as `.bak`: in the workspace, and in the
home where it is the Orbi's own (Docker, straight on a Mac). During a run, `check_tool` refuses in every
mode to change these files; the same names in a folder of a project are free. And `adapters::run` ends
a run in which a shell command (Claude Code: also a written file) worked although the hook never asked
(`Adapter::acted`, `errors::Kind::Unchecked`). The hook of Codex 0.180.0 was seen
working with an invented model, not in a run with a real account, the one of Cursor not at all: for them (`WARNS_ONLY` in `adapters/mod.rs`) the run goes on and the chat says once per Orbi and
program version that approvals do not work there. The check says "ever", so a hook that is switched off in the
middle of a run is found only by the next one.

Typing and key presses on a computer screen (`botctl screen type|key`) are not
judged by the hook for any program: the command asks the server (`POST /api/orbi/screen/check`),
so every program gets the same card. Connector-specific payloads and the outstanding Codex/Cursor live acceptance remain
subject to the separate real-account verification.

Every Orbi has an approval mode ([ADR 33](adr/0033-approval-modes.md)). One function,
`App::mode_allows` (`approval_review.rs`), is asked wherever a card would be made: by the
gate in `approval_cards.rs`, by `relay_check`, by the draft paths and by the card of the app
bridge. Money, `order:` and `grant:` cards and matching "ask first" rules always get the card.
`all` allows the rest, `auto` asks a small model without tools (`oneshot.rs`; Haiku of Claude
Code, else the small model of Codex, else the memory summary's model, the choice kept for
5 minutes or until a failed review or a changed sign-in or key; 12 seconds, answer
`{"decision":"allow"|"ask"}`, anything else makes the card; the same action is reviewed once
per turn, and an action the user just denied is not reviewed again), `ask` allows nothing
and lets all nine reasons ask. A command that could not be read (`*:unklar`) always gets the
card. The reviewer also sees what the action sends or runs, and its time comes out of the wait of
the route, so `check-tool` answers before the hook's own timeout (`HOOK_GRACE`). What a mode
allowed goes to the work log, the run prompt and every turn name the mode, and only the user can change it.

Ordinary approval cards have no expiry, including cards from background work. A late decision
wakes the Orbi with an `[event]`. A new direct request closes pending ordinary approvals.
Status questions leave them open. Grant requests (`grant:`) and legacy `order:` approvals
survive new messages and expire after 15 minutes. `APPROVAL_TIMEOUT_MINUTES` (default 30)
controls only how long a waiting tool hook or
`botctl approve` holds on before it answers “not answered yet”. The card shows no clock. “Ask
first” rules win over “always allow”; optional Orbi and text matchers narrow a rule.
“Always allow” exists only for the reasons that are not money, permanent deletion, a message in
the user's name, publishing or account and security settings ([ADR 12](adr/0012-no-always-allow-for-risky-reasons.md)):
the server answers `400 allow_rule_not_possible` for such a rule, cards of those reasons carry
`alwaysAllow:false` and show no “Immer erlauben”, a one-time migration deleted the old allow rules
and the runtime ignores any left over. Ask rules work for every reason.
One allowed card covers the rest of the user's request for that reason (not money, not deleting, not a
`mac_ui:` action) until the user writes again, also in the `[event]` turn of a late decision; a
full path the Orbi listed in its reply right before the user's message counts as named by that
message ([ADR 16](adr/0016-one-approval-per-request.md)); its `botctl say --here` sentence about a
delegation is skipped there ([ADR 23](adr/0023-chat-as-messages.md)).

Question cards accept 2–9 options or no options for yes/no and text-only questions.
The server validates the selection and accepts each answer once. Up to ten questions
can share one interaction ([ADR 18](adr/0018-one-card-for-every-question.md)).
In a group the card is a row of the group and its answer wakes only the asker (`group_question.rs`,
[ADR 20](adr/0020-group-conversations.md)).
Human handoffs distinguish done from declined. A late answer can start a new turn.

Submitting the chat's `payCard` with a new or saved card approves exactly one order and
amount. It expires after 15 minutes. A purchase needs no second approval. The server
uses a pay recipe, the Orbi's browser with the Orbi paused, or a live-screen handoff.
The vault can retain the number, expiry and holder. Each manual payment needs a fresh code. Changing the
address cancels the order and starts checkout again ([ADR 31](adr/0031-pay-card-in-chat.md)).
An eligible scheduled routine can pay within a user-approved [purchase grant](api.md#purchase-grants).

Outbound email and messages use draft cards with recipients, channel, optional subject,
body and the stored plugin delivery action. `botctl send` and connector hooks send only
when the user explicitly requested that exact send in the current user turn. Otherwise they
create a draft; routine, peer and all other background turns always draft. “Always allow”
never bypasses this rule. Only the authenticated user routes edit, discard or send a card.
Edits also update the delivery arguments. A mail draft names its mailbox (`sender`,
`mail/mailbox.rs`) and goes out from that one only. `outbound.rs` owns the cards and the replaceable
sender used by plugins.

## Docker sandbox and computer lifecycle

See [ADR 6](adr/0006-docker-sandbox-per-orbi.md). The long-lived container has its
own root filesystem, writable home, workspace, harness sessions and browser profile.
`computer_rest.rs` decides what it keeps while the Orbi rests: the browser is closed two hours after the last
activity, unless the Orbi is paused, an order can still be paid, a handoff is unanswered or someone looks at the live screen.
A container on an older image is replaced before a turn, but stays while its last turn is less than six hours old
(for 48 hours at most). It also stays while the user has the live screen open and for six hours after, while a handoff
is unanswered or an order can still be paid (a week at most), and for the turn after a handoff.
It has a read-only root, bounded tmpfs (temporary files go to `TMPDIR=/orbitbot/tmp` on the
disk, tidied only when the disk runs short, see "Disk space"), no capabilities or published ports, and
PID/CPU/memory limits. Only its own `DATA_DIR/bots/<id>`, fixed `MEMORY.md` and
prompt mounts, generated passwd/group files and the Orbi API socket are mounted.
The canonical shared `USER.md`, SQLite file, other Orbi folders and server
environment file are not mounted. The short-lived containers that list a program's models run
with the same limits (no capabilities, no new privileges, PID/memory/CPU limits, read-only when
a home is mounted).

The Orbi can write its own folder, so the server never follows links there.
`MEMORY.md` and the prompt library are separate mounts the Orbi cannot replace. Before a
container is created, the server replaces links at mounted paths, writes generated
files and the stop marker as new files, and reads memory only from plain files.

Containers are created lazily, restarted after a stop and recreated when the image,
socket, limits or mounts change without deleting Orbi state. Reset removes the
container so the next run uses the current image but keeps workspace, browser and
login state. Wipe also clears that private state and the saved harness session.
Chats, memory, routines and work logs survive both. Turns submitted during a reset
remain queued. Deleting an Orbi removes its managed container and private directory.

Selected credential files for Codex, Cursor and Antigravity seed the matching absent
sandbox state. The login home (`DATA_DIR/auth/<program>/home`) is the one source: before
and after every run, copies older than it get the current login, and the server renews
the Codex login itself ([ADR 17](adr/0017-server-renews-logins.md)). Claude Code keeps
its login itself in one folder that its Orbis mount read-only
([ADR 37](adr/0037-claude-code-keeps-its-login.md)). Operator login and account limits
are documented in [Deploy](deploy.md).

## Large files and disk space

`botctl mac move` (ADR 45, `mac_move.rs`, `apps/macos/src/bridge/transfer.rs`) hands a finished file to the Mac in
pieces of 4 MiB and deletes the Orbi's copy only after the Mac read the same size and SHA-1 from its disk. A job is a
JSON file in `DATA_DIR/outgoing` beside a second name (hard link) of the file, so nothing the Orbi or a tidy removes
meanwhile loses it, and it survives a restart. A job that failed or waits longer than a day is told in the chat
and tried again; it is never deleted by age. In the settings the user can try again or cancel (the file stays with
the Orbi); for a deleted Orbi: save it on the Mac, or delete it after a confirmation. Straight on a Mac the app clones the file instead of taking pieces.

Temporary files are no longer deleted by age alone. Every half hour the server looks at the free space; below what the
next image build needs (containers) or 10 GB (straight on a Mac), and while no Orbi works (below 2 GB at once), it
removes temporary files older than two days, then unnamed images and the build cache.

## Straight on the Mac

The fourth way (`COMPUTER=mac`, [ADR 38](adr/0038-straight-on-the-mac.md)) needs neither a server nor a VM. The Mac app
carries `orbitbotd` and `botctl` for Apple silicon with the prompts in `Contents/Resources/resources/server`, built from the
same commit and signed with the same certificate as the app (`apps/macos/build-server.sh`, `sign-server.sh`). They have the
hardened runtime and no entitlements, so that no other program of the user can attach a debugger to the server and read its
memory. The app starts the server as its own child on loopback and stops it when it quits; there is no LaunchAgent.

All data is in `~/.orbitbot-mac`: `data/` is `DATA_DIR`, `programs/` holds the privately downloaded Claude Code and Codex, `t/`
the short temporary folders. Every run of an Orbi starts under `sandbox-exec` with a profile that starts from "nothing is allowed":

- It reads macOS itself and its programs, and writes only its own folder and its `TMPDIR`. Files of the user, other Orbis,
  the vault key, the database and the keychain stay closed.
- It reaches the internet, but nothing on this Mac except its own API socket and the ports of its own browser.
- It cannot send Apple events, open apps, start launchd jobs or see the screen. Everything outside its folder goes through
  `botctl mac` and the approval rules, as from any other computer. Commands that run there cannot read `~/.orbitbot-mac`.

Limits of this protection: everything runs as one macOS user, there are no hard limits for memory and processor, and a program
of the user outside the sandbox can read the environment of other processes of that user. OrbitBot therefore puts no token into an environment variable here;
a value that `botctl secret run` hands to a program is readable for the user's other programs while it runs, not for other Orbis. `sandbox-exec` is
marked as deprecated by Apple.

There is no live screen, no teaching, no speech input, no 1Password, no command-based MCP server and no paying by OrbitBot.
The prompts say so: lines for this computer carry the feature word `mac` ([prompt library](../share/prompts/README.md)).

## Web UI

The UI is plain HTML, CSS and JavaScript modules in `crates/server/assets/`, embedded with
`include_bytes!` and served from one static table in `main.rs` (ADR 3, ADR 7). It rebuilds
the old Orbit app's screens with [HeroUI-style components](adr/0019-heroui-pro-rebuild.md)
and Gravity UI Icons 2.24.0 vendored in `core/icons.js`.

- `core/app.js` owns the shared state: the store (Orbis, groups, current chat, server
  settings), the router (`#bot=<id>`, `#group=<id>`), navigation widths, theme, motion and
  accent, and the **one live event stream** of the page. It opens the single `EventSource`,
  applies `bot`, `status`, `message`, `group`, deletion and `settings` events to the store and
  then hands every event to the screens through `onServerEvent`. `boot()` loads state,
  settings and groups, opens the chat from the link or the main Orbi, then goes live.
- Every setting lives on the server (`GET/PUT /api/settings`). The browser keeps only caches
  and per-browser state in `localStorage`, including the outbox for retrying unsent messages,
  theme, motion and accent (so the first paint does
  not flash), `orbit.leisten.v1` (sidebar and panel widths, collapsed state),
  `orbit.erststart.*` (onboarding progress), `orbit.modelle.v1` and `orbit.stufe.*` (model
  list and effort per program), `chat-geschlossen` (dismissed cards) and the legacy `orbi-look`
  (older servers kept the Orbi look there; it is migrated and removed).
- Screens: `sidebar.js` (pins, chat list, archived chats, Neu and profile menus), `chat.js` (header, messages,
  cards, composer), `orbis.js` (right-click menus, Orbi and group editors, right panel with
  Aktivität, which begins with the job of the Orbi, and Bibliothek with the files of the chat: the page
  searches, sorts and filters the whole list itself; and Computer/live screen), `settings.js`
  (seven settings pages plus the Tresor), `search.js` (⌘K), `routines.js` (overview of all routines,
  change form, run history), `skills.js` (skill editor; the list is the Skills page in the settings) and
  `onboarding.js` (first-run setup). `orbitbot.js` only starts the app.
- `chat.js` works out the HTML of every row of the chat; `core/feed-rows.js` keeps the elements of the rows whose HTML
  did not change and builds only the others. Code that changes a row by hand calls `redrawRow()` for it. An open chat
  that follows its end keeps at most 300 messages (`SHOWN_MAX`), the older ones load again.
- One building block per job, all in `core/ui.js` and `core/slider.js` (the guide is at the top of
  `orbitbot.css`): `modal()` for every dialog (focus trap and restore, Escape, backdrop;
  `confirmDialog` is built on it); `placePop()` and `closePops()` for every menu, context menu
  and submenu (one `.pop` look, one keyboard handler); one moving slider indicator
  (`slider.js`) for every tab bar, segmented control and pill group, in the server UI and in
  the Mac window (reduced motion: no glide); one watcher in `core/ui.js` for what scrolls sideways (tables, code, drawings):
  it fades the side that goes on and gives a table its arrow; `loadingRing()`/`loadingBar()` for every wait state;
  `layoutGlide()` for the sidebar and panel toggles (compositor-only `transform`, no layout
  animation); `core/model-picker.js` for every model choice (chat bar, Orbi editor, settings); `<orbit-dropdown>` (`dropdown()`/`dropdownHtml()`) for every other choice list, so no native
  `<select>` (macOS would draw its own popup menu) is left; one avatar palette and tabular numbers in
  `core/tokens.css`. `slider.js` also remembers sliders and switch knobs across `innerHTML` rebuilds and
  replays their move on the new element (a transition cannot run on a new element).
- Server errors reach the person in German through `germanError`, which looks at the error
  `code` first and only falls back to text rules for unknown codes.
- Screens talk through window events (`orbit:open-settings`, `orbit:new`,
  `orbit:open-vault`, `orbit:open-setup`, …) instead of importing each other's internals.
- First-run setup shows while `settings.setupDone` is `false` (a brand-new installation).
  The server holds the `[first run]` greeting of Orbis the user creates meanwhile, so setup can
  rename the auto-created primary Orbi first; finishing setup releases the greetings.
- The server's CSP forbids inline `style` attributes; screens set dynamic styles through the
  CSSOM.

## Native macOS app, live screen and takeover

`apps/macos` is a Tauri 2 shell in a separate Rust workspace. It connects to an existing
installation or provisions a fresh Ubuntu server with a matching Linux bundle. On Apple
silicon, **On this Mac** runs the server [straight on the Mac](#straight-on-the-mac) or in a private Ubuntu 24.04 arm64 VM. For the VM `lima.rs`
uses a private Lima home, verified downloads and no host directory mounts. Each Orbi
still has a Docker sandbox inside the VM. Like the server straight on the Mac, the VM works only while
OrbitBot is open: the app shuts it down (`limactl stop`, not forced) when it quits or connects another
way, and starts it again when a lost connection comes back. The development setting `COMPUTER=local`
runs programs directly as the server account.

`connection.rs` opens an SSH tunnel and checks `/healthz` before loading the shared web UI
on loopback. A fresh installation can open onboarding before setup finishes. On connection,
the app updates an older local VM server automatically and offers an update for a remote
server. The settings switch Mac access off and on (commands `mac_access_paused`/`set_mac_access_paused`); switching it on again
asks in a macOS dialog, because any script of the page can call the command. The pause survives
an app restart, and a pause that cannot be saved or lifted is reported. A log of the kind of each access lies in the app's folder (`Mac-Protokoll.log`).

The local port of the tunnel is part of the page's address, and with it of `localStorage`. `origin.rs` keeps the last port of
every server in `tunnel.json` and tries it first; it also ends an `ssh` that a crashed app left on it. When the port has to
change, `carry.rs` copies drafts, their files and the outbox to the new address before the page opens.

The menu bar shows the figure of the main Orbi as a template image (`icons/tray`, drawn by `make-tray-icons.mjs`) and a
menu with: open OrbitBot, a new message to the main Orbi, the open approvals with their number, the last active Orbis,
settings, check for updates, quit. The app asks `/api/bots` and `/api/approvals` through the tunnel for it (`src/tray.rs`). It also ends what is running (the command's process group, a file being sent,
a Cua Driver call, typed text); a program that a finished command left in the background runs
on. Quitting stops a running command too, with `SIGTERM` and half a second before `SIGKILL`. `Info.plist` names why the app asks for Apple events, calendar, reminders and contacts:
`mac run` children act in the app's name, and macOS refuses them without asking otherwise. See [Install](install.md#with-the-macos-app) for setup and removal.

The server-hosted UI may call a fixed allowlist of app commands (ADR 7), guarded in two
layers. First, Tauri capabilities: `capabilities/local.json` gives the bundled setup window
its connection commands plus the native ones; `capabilities/server.json` lets only
`http://127.0.0.1:*` call `app_status`, permission status/request/settings,
`set_open_at_login`, `set_background_work`, `app_update_status`/`app_update_check`/`app_update_auto`/`app_update_install`
(a newer version of the app, `src/update.rs`, [ADR 42](adr/0042-the-app-updates-itself.md): none of them takes a version, an
address or a path), `notify`, `change_server`, `map_apps` (the map apps of this Mac with their icons, for "In Karten öffnen"), `file_open_with_apps`/`file_open_with`/`file_thumbnail` ("Öffnen mit" and the macOS thumbnail of an attachment, [ADR 25](adr/0025-open-files-on-the-mac.md): they take only an attachment id and an app of the list handed out before, `src/files.rs`), `get_app_icon`/`set_app_icon`
(the app icon is fixed to the light one; both answer "light" for older pages), `mac_apps`/`mac_app_connect` (the apps of this Mac with icon and permission for "Plugins > Mac", `src/mac_apps.rs`: only an id of a fixed list; macOS tells the state of "Automation" only for a running app, so the last answer is kept and marked `lastSeen`), `dictation_state`/`dictation_install`/`dictation_remove`/`dictation_transcribe {audio, mime, lang}` (on the device only, `src/dictation.rs`; the answer is `{text, by}`, with `partial` and `notice` when only a part of the recording became text and `fallback` when Apple stood in for a model), `dictation_model {id, action}` (`load`, `cancel`, `use` or `remove` one of the fixed speech models, `src/speech_models.rs`; `dictation_state` lists them under `models`), `mac_access_paused`/`set_mac_access_paused {paused}` (the answer is `{paused}`, with `declined` when the question to switch it on again was not answered with "Allow") and `get_app_theme`/`set_app_theme` (dark, light or system, mirrored
from OrbitBot's settings for the setup window and the permission helper), `set_app_language`
(German or English for the menu bar and the app's own dialogs; every input is checked against a
fixed list), plus the window
permissions for dragging and maximizing the title bar (`core:window:allow-start-dragging`,
`core:window:allow-internal-toggle-maximize`); `capabilities/drag-helper.json` serves only the
permission helper window (`permission_status`, `drag_helper_done`, drag). Second,
`src/access.rs` re-checks every call against the exact port of the current tunnel, so
another loopback service never gains app commands. Only one OrbitBot app runs at a time: an
`instance.lock` file lock in `~/Library/Application Support/OrbitBot/` (released when the process
ends, also after a crash) makes a second start bring the running app to the front
(`open -b dev.orbitbot.Orbit`) and exit. The server UI can neither read a file of the Mac nor
change the SSH target; `change_server` only reopens the bundled setup window.

Once connected, the app asks the server where its login key is and for a proof of it (`GET /login?challenge=`), reads that
file over the same SSH access (`cat`, else `sudo -n cat`), keeps the key in memory and sets it as an HttpOnly session
cookie of its window before the window loads the server's page; `files.rs` sends it as well. When it cannot read the file,
the page asks the user for the key; the app takes it over from its window's cookies and keeps it in the macOS keychain
(`keychain.rs`), the only place on the Mac where it is ever stored. It uses no key the server did not prove, and logs none.

The app also owns a mode-0600 Unix socket in its Application Support directory. On a Mac,
`botctl screen shot/click/type/key` calls that local bridge instead of running an SSH-attributed
CLI. Rust uses Core Graphics, ImageIO and Accessibility APIs directly, so Screen Recording
and Accessibility permissions belong to OrbitBot.app. `mac run` returns two seconds after a
background program leaves its pipes open; the program keeps running and its output is read and
discarded, so it never gets a broken pipe. Screenshots return PNG bytes to `botctl`;
click, Unicode text and key events use `CGEvent`. No SwiftUI, `screencapture` or `cliclick`
is involved.

Docker sandboxes start Xvfb, an XFCE desktop (panel, file manager, terminal, browser;
Openbox in older images) and x11vnc on display `:99` through the image's `orbitbot-desktop`
script, so the live screen is a full Linux desktop the person can use; agent-browser uses that
display with its existing private profile. `screen.rs` proxies VNC over the authenticated
WebSocket `/api/bots/:id/screen` through `docker exec socat`, so no VNC port is published.
The web UI embeds vendored noVNC 1.6.0. Docker `botctl screen` uses ImageMagick and xdotool.

SSH Mac screens open a dedicated `ssh -W` connection on demand, independent of the
per-run API tunnel and the native app's screenshot/input bridge. Mac Screen Sharing is
operator-installed; VNC credentials are requested only when needed and are never persisted.
`local` remains development-only and has no live-screen guarantee. Screen upgrades require a
same-origin `Origin` header. The UI is view-only until takeover starts and disconnects on chat changes.

Takeover holds even an idle Orbi and interrupts only the harness process, not the desktop,
browser or VNC server. Stop and shutdown override pause. Finishing reuses a queued long-task
continuation or creates one `[event]`, and settles an open handoff without a second turn. Work for
another Orbi and the run of a routine go on themselves instead, so their result still reaches the next one.

## SSH computer and optional speech input

Before each run the prompt library and private memory copies are placed under
`COMPUTER_WORKSPACE/.orbitbot`. The command gets its own reverse tunnel to the
Orbi-only Unix socket and runs in a remote process group. Stop, timeout and shutdown
set a start barrier, terminate the group and close that Orbi's browser session.
Edited memory returns at run end, followed by the same shared-memory merge. Deletion
and wipe also clean the Orbi's remote private directory; the shared remote workspace
is never wiped.

Speech input is on when the `orbitbot-speech` image exists (built by the installer in the
background, model chosen by server size) or `TRANSCRIBE_COMMAND` is set. When `TRANSCRIBE_COMMAND` names a local
executable, `POST /api/transcribe` writes one bounded audio upload to a temporary
file, runs that command and returns its stdout as text. The supplied Parakeet
wrapper uses NVIDIA Parakeet TDT 0.6B v3 locally through ONNX Runtime. ffmpeg,
Python, `onnx-asr` and the model cache are optional external runtime components,
not Rust dependencies or a cloud transcription service. See [Deploy](deploy.md).
The Mac app has a second way (setting `dictationOn`): `dictation_transcribe` recognises on the Mac and the server is not
asked. A downloaded model goes first (`speech_models.rs` has the list and the download, `speech_worker.rs` runs it with
transcribe.cpp in a helper process), Apple's on-device recognition (`dictation.rs`) without one or when it fails
([ADR 52](adr/0052-speech-models-on-the-mac.md)).

## Limits

- Harnesses run with permissions off. On a `local` computer an Orbi can read the
  server's files, including `.env` and the login key, and so call user routes.
  Use Docker on the single VPS or a separate SSH computer instead.
- An Orbi with Mac access runs commands as the user of the Mac. Commands, paths and clicks that go to OrbitBot itself are
  refused, and the user routes want the login key ([ADR 35](adr/0035-orbitbot-is-the-users.md)). A command that hides
  what it does can still use the user's or the app's SSH key, read the data of a browser that is signed in to
  OrbitBot, or take the place of the tunnel. This cannot be fixed inside OrbitBot; switch Mac access off, or use a
  separate macOS account.
- The Mac app's bridge socket accepts `/mac/*` only from the process of its own SSH tunnel; `/screen` stays open for
  `botctl` on this Mac. Another program of the same user can still get through that tunnel's process or take the
  permissions it was granted itself.
- A `local` computer cannot isolate Orbis from each other. All Orbis and the server run as
  one operating-system user, so any Orbi can read another Orbi's files and environment
  (`/proc/<pid>/environ`) and the program API keys it is handed. This cannot be fixed
  inside OrbitBot; use `COMPUTER=docker` (the default for the VPS install), which gives each
  Orbi its own container.
- On an SSH computer, environment values (program API keys, injected secrets, the Orbi
  token) are not part of the ssh command line, where `ps` would show them. They are copied
  over ssh's standard input into a private (mode 0600) temporary file that the command
  sources and deletes before it starts. Orbis on that computer still share its one account,
  so the same-user limit above applies there as well.
- Environment values of a run go to `docker exec` by name only, so `ps` does not show them; only names
  such as `PATH` or a proxy, which are refused for secrets, are arguments. Whoever can use Docker on the
  host can still read all of them. Keep the host free of other users.
- The service account can control Docker and is therefore trusted on the host.
  Harness containers never receive the Docker socket.
- Docker isolates filesystem and process access; it does not remove provider account
  sharing limits or make untrusted model output safe outside the configured approval
  rules.
- The chat shows an attachment in one preview window (`core/file-preview.js`): pictures, PDF in a frame, video, audio, text and
  code with colours, Markdown, CSV and TSV as a table, JSON, HTML as a running page. Nothing from a file runs in the app's own page: Markdown is
  escaped, SVG is only an `<img>`, no inline handlers or styles (the page's CSP). An HTML file runs in a sandboxed frame of its own
  origin without network ([ADR 51](adr/0051-html-files-run-in-the-preview.md), `preview.rs`, `preview-prelude.js`). The server's attachment answer carries
  `Content-Security-Policy: sandbox; default-src 'none'`, except a PDF (`default-src 'none'` only): Safari and Chrome show no
  PDF in a sandboxed document (checked in both, 2026-12-08). In a browser the window still offers "open in a new tab"; the Mac app does not.
- Direct and group attachments reach local, Docker and SSH computers. For SSH, each
  turn transfers a snapshot of the referenced files from that member's own folder.
  Slack as a native channel remains deliberately
  later. Native Mac screenshots and input require the running OrbitBot app and its user-granted permissions.
- Vault masking covers server-owned output paths. A command that deliberately writes an
  injected value into its own files or a separate process remains outside that guarantee;
  the prompt forbids this and the model never receives the value as an argument.

## Web UI development

The UI files are embedded in `orbitbotd`. With `WEB_DIR=<repo>/crates/server/assets` a
development server reads the same allowlisted files from disk on each request instead, so
UI edits show after a reload. New files still need an entry in `WEB_ASSETS`.
