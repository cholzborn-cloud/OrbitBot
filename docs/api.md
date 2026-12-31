# HTTP API

`orbitbotd` serves a JSON API, one Server-Sent Events stream and a bundled web UI. Any frontend can use these routes.

## Errors

Every failure answers `{"error":"…","code":"…"}`, also those of the login check, unknown
paths and malformed requests (never plain text). `error` is an English sentence for logs and
Orbis; `code` is a stable snake_case word that frontends map to their own text. A code that
has no specific meaning is the name of the status (`bad_request`, `unauthorized`, `forbidden`,
`not_found`, `method_not_allowed`, `conflict`, `rate_limited`, `too_large`,
`unsupported_media_type`, `unprocessable`, `internal`, `upstream_failed`, `unavailable`,
`timeout`). On the mission routes (`/api/orbi/mission/*`, and `step` of `/api/orbi/ask`) `error` is a German sentence for the Orbi, like `delegation_limit`. A database failure there answers `500 internal` with "Das hat gerade nicht geklappt. Versuch es gleich nochmal."; the cause goes only to the server log. Status codes:

| Status | Meaning |
| --- | --- |
| `400` | Invalid input, including a body that is not valid JSON |
| `401` | Login missing or wrong (`WWW-Authenticate: Basic`, an HTML page when a window opens `/` without a login); an Orbi route without a run token; a wrong webhook key |
| `403` | Not allowed: wrong `Host` (no password), an Orbi token on a user route, a cross-site write (see Auth), an Orbi without the right to do this |
| `404` | Unknown path, or an Orbi, message, attachment, draft or other object named in the path (an id inside a request body that does not exist is `400`) |
| `405` | Known path, wrong method |
| `409` | State conflict: stale version, already answered or decided, Orbi is working, file exists |
| `413` / `415` / `422` | Body too large, wrong content type, JSON of the wrong shape |
| `429` | Too many wrong webhook keys for one routine (10 per minute; the right key still works) or too many wrong passwords from one sender (10 per minute; then the right one waits, too) |
| `500` | Server fault, also a database write that failed (`internal`, "The database could not save this"): nothing is half-saved and the server keeps running |
| `502` / `503` / `504` | A plugin, Composio, a network call, a program, the Mac or the speech tool failed (`502`), is missing (`503`) or did not answer in time (`504`) |

Codes the web app and the Mac app map to German sentences:

| Code | Status | When |
| --- | --- | --- |
| `orbi_working` / `group_working` | 409 | The Orbi or group is busy. Queued turns, open plans and open handoffs also block clearing the chat; what is left of an ended plain ask does not. |
| `group_empty` | 409 | The group has no members. Add Orbis before sending a new message. |
| `stale_version` | 409 | The Orbi changed since `version` was read |
| `already_decided` / `already_answered` | 409 | Approval or card was answered before (also from another window) |
| `primary_confirm_needed` / `primary_orbi_protected` | 409 / 403 | Moving the primary role needs `confirm:true`; only the user deletes the primary Orbi |
| `deletion_in_progress` | 409 | The Orbi is being deleted |
| `name_taken` | 409 | `POST`/`PATCH /api/bots` (also `botctl orbi`): another Orbi already has this name, compared without case and outer spaces. A change that keeps the name passes |
| `retry_not_possible` | 409 | `POST /api/bots/:id/retry`: not the newest failed work, retried already, or the Orbi is working or has work waiting |
| `group_paused` | 409 | “Jetzt ausführen” or a webhook of a group routine while the user has every member paused (or the Orbi whose check script looks first). The run is recorded as `skipped` |
| `routine_running` | 409 | `POST /api/routines/:id/run` while a run of that routine is queued or running |
| `delegation_limit` | 409 | `botctl ask` would pass a task on more than 4 Orbis deep, or two Orbis already asked each other 6 times in one task ([ADR 14](adr/0014-durable-delegations.md)) |
| `mission_not_here` | 403 | `botctl plan`, `step` or `finish` in an `[agent]` turn: a delegation has no mission of its own |
| `no_mission` / `no_plan` | 409 | The chat has no open mission; the mission has no plan yet (`step add` on revision 0) |
| `plan_exists` / `stale_plan` | 409 | A plan exists (use `revise` or `new`); the plan changed meanwhile (the text names the revision) |
| `step_state` / `mission_state` | 409 | The step or the mission cannot move from its status |
| `mission_open` | 409 | `finish` with open points; the text lists them |
| `step_not_found` | 404 | The mission has no such step |
| `mission_not_found` | 404 | `GET /api/missions/:id` for an unknown id |
| `chat_invalid` | 400 | `?chat=` is missing or not `bot:<id>` or `group:<id>` (`GET /api/missions`) |
| `mission_invalid` / `step_invalid` / `action_invalid` / `reason_required` / `done_when_required` / `steps_required` / `proof_kind_invalid` / `unknown_orbi` | 400 | A mission body does not fit (store rule, step spec, action, missing reason, done-when or steps, a proof kind only the server may set, unknown `@Orbi`) |
| `text_too_long` | 413 | A message of the user is longer than 100,000 characters; it is refused, not cut |
| `name_required` / `text_required` / `routine_incomplete` / `version_required` | 400 | A required field is missing or empty (an empty `name` or `instruction` in a `PATCH` is refused, not ignored) |
| `figure_invalid` / `effort_invalid` / `emoji_invalid` / `query_invalid` / `approval_mode_invalid` | 400 | A value is not one of the allowed ones |
| `asker_left` | 409 | The Orbi whose question card is answered is no longer in the group |
| `ids_invalid` | 400 | `POST /api/orbi/history/forget` names no message or note, or something that is neither |
| `schedule_invalid` / `at_in_past` | 400 | A routine's `cron` or `at` is not valid or not in the future |
| `mail_account_missing` / `mail_trigger_invalid` | 400 | A mail trigger names a mailbox that is not connected (or not active), or does not fit (toolkit not `gmail`/`outlook`, a group routine, a schedule together with a trigger, bad filters, a manual run of a mail routine) |
| `routine_model_invalid` / `routine_check_invalid` / `routine_next_invalid` | 400 | A routine's own model, its check script or the Orbis after it are not possible |
| `mail_trigger_unknown` / `mail_event_unknown` | 404 | The routine has no mail trigger; `botctl draft --reply-to` names a mail this Orbi's routines never got |
| `mail_reply_unavailable` | 400 | A Gmail mail without a thread id cannot be answered in its thread |
| `wrong_harness` / `answers_only` / `handoff_no_attachments` / `card_not_answerable` / `ask_self` / `question_needs_a_card` / `job_check` / `answer_the_user` | 400 (`job_check`, `answer_the_user` 409) | A request that does not fit the object |
| `card_without_photo` | 409 | `POST /api/orbi/show`: a place has no photo; said once per turn, before the card is in the chat. The same call again shows it as it is |
| `pay_card_is_the_answer` | 409 | `POST /api/orbi/say` under the pay card of this turn; the same call again posts it |
| `card_invalid` / `card_kind_reserved` / `card_image_not_attachment` | 400 / 403 / 400 | `POST /api/orbi/show`: the card does not fit its type (the text names the field), a `flights` card has prices for both ways but no way back, the type is built by the server only (`cart`, `order`), or a picture is not an `attachment:<id>` of the calling Orbi or `/api/tiles/…` (web links are fetched into attachments first; one that cannot be fetched is dropped, not refused) |
| `own_app` | 403 | `POST /api/orbi/mac/run`, `pull`, `push`, `ui` and `screen/check`: the command, path or call goes to OrbitBot itself (its server, its files or its window). Refused before any card ([ADR 35](adr/0035-orbitbot-is-the-users.md)). The pre-tool hook refuses the same in a shell command; the words a plain `botctl say`, `ask`, `plan`, `task` and the like only say do not count, unless something runs in them or takes them up |
| `mac_no_command_servers`, `mac_no_onepassword`, `mac_no_speech`, `mac_no_screen`, `mac_pay_yourself`, `mac_no_grants` | 409 | Only with `COMPUTER=mac`: this does not exist there, with a sentence for the user in the app language (see [Straight on the Mac](#straight-on-the-mac)). Teaching answers `teach_needs_screen` |
| `operate_invalid`, `operate_secret` | 400 | `POST /api/orbi/mac/operate`: the order is incomplete or too long, or the goal or a value holds a vault value |
| `operate_busy`, `operate_handed_over` | 409 | `POST /api/orbi/mac/operate`: one already runs for this Orbi, or this order (goal, app, window and values) was handed over twice in this turn |
| `order_expired` / `pay_invalid` / `secret_kind` / `secret_not_found` | 409 / 400 / 400 / 404 | `POST /api/orders/{id}/pay`: the pay card is past its 15 minutes; `GET /api/secrets/{id}/form-values`: the entry is not an address or payment card, or does not exist. A pay card with a bad number, expiry or CVC answers `pay_invalid` (400) |
| `pay_card_expired` / `pay_card_gone` / `pay_address_gone` / `pay_address_invalid` | 400 | The pay card: the card has expired; the saved card was deleted or cannot be read; the saved address was deleted; the typed address is incomplete or none was given |
| `form_already_filled` / `form_name_taken` / `form_incomplete` | 409 / 409 / 400 | `POST /api/secure-forms/{id}`: saved before (another window); the vault holds another entry with this name; a field the kind needs is empty |
| `storage_full` / `orbi_stopping` | 507 / 409 | `DELETE /api/bots/{id}`: no room to hand the Orbi's group files over; its run has not ended within 15 seconds. The Orbi stays, deleting again is fine |
| `use_order` | 409 | `botctl approve --reason geld`: purchases go through `botctl order create` |
| `command_asks` | 409 | `botctl approve` right after a command was refused because its reason was missing: that command asks the user itself once it says why. A second call asks as usual |
| `place_not_found` / `place_unavailable` / `place_busy` | 404 / 502 / 429 | `GET /api/orbi/weather` and `/place`: Photon knows no such place, did not answer, or too many lookups wait at the one-per-second limit |
| `weather_unavailable` | 502 | `GET /api/orbi/weather`: Bright Sky or Open-Meteo did not answer or answered nonsense |
| `map_unavailable` / `map_out_of_range` | 502 / 400 | `GET /api/map`: the map data could not be fetched; point, zoom or size outside the limits |
| `logo_not_found` / `logo_domain` | 404 / 400 | `GET /api/logos/{domain}`: the site has no favicon OrbitBot accepts (or too many new sites were asked just now, or with `?cached=1` none is kept yet); the domain is not a plain host name |
| `teach_needs_screen` / `recording_active` | 409 | `POST /api/bots/{id}/teach`, `POST /api/orbi/teach`: teaching needs the live screen of a work computer in a container (not on a local computer, and not with the browser off); the Orbi is being taught already |
| `skill_invalid` | 400 | `POST /api/orbi/skills/draft`: the draft does not fit (name, description, steps with `intent` and `check`, input names) or holds a secret value |
| `import_too_long` / `onepassword_invalid` | 400 | Memory import: more than 200 lines or a line over 300 characters; `PUT /api/onepassword`: no usable token |
| `allow_rule_not_possible` | 400 | An `allow` rule for `geld`, `loeschen`, `nachricht`, `veroeffentlichen` or `system` |
| `not_allowed` / `forbidden` / `cross_site` | 400 / 403 | The Orbi or the page may not do this |
| `draft_not_found` / `draft_already_handled` / `no_sender` / `send_refused` / `draft_field_fixed` / `draft_too_long` | 404 / 409 / 502 / 502 / 400 / 400 | Draft routes: unknown draft; already sent, discarded or being sent; no plugin can send it; the service behind the plugin, or Composio itself, refused the message (nothing went out, it can be sent again); the plugin action has no argument the changed field could fill; more than 500 addresses in one field, 500 characters in one address, 1,000 in the subject or 100,000 in the text (a draft is never cut; what a plugin call brought along and nobody made larger stays) |
| `draft_attachment_unknown` / `draft_attachments_unsupported` / `draft_attachment_missing` / `draft_attachment_changed` / `draft_attachment_upload_failed` | 400 / 400 / 404 / 409 / 502 | A draft's `attachments` id does not exist or belongs to another Orbi (or the list is longer than 10); the plugin action has no file argument (or takes one file and got several); a stored file is gone; a stored file is no longer the one that was attached (nothing is sent); the upload to Composio failed |
| `folder_name_invalid` / `folder_path_invalid` / `folder_empty` / `attachment_is_folder` / `draft_attachment_folder` | 400 | Folder upload: the folder name or a file path is not plain, the folder holds no file that can be sent; a folder cannot be downloaded or sent in a draft |
| `preview_not_html` / `preview_frame_only` | 400 / 403 | `GET /api/attachments/{id}/preview`: the file is no HTML; a browser opened the address as a page of its own |
| `folder_too_many_files` / `folder_too_large` | 413 | A folder holds more than 1000 files or 500 MB |
| `folder_path_exists` / `folder_busy` / `upload_unknown` | 409 / 429 / 404 | The path was sent twice or a file is in the way; 16 uploads are open, or 2 for this Orbi; the upload is unknown, finished or another Orbi's |
| `composio_key_missing` / `composio_key_invalid` / `composio_key_rejected` | 400 / 400 / 502 | The Composio key is missing, does not look like a key, or Composio refused it |
| `composio_unreachable` / `composio_not_found` / `composio_refused` / `upstream_rate_limited` / `upstream_timeout` | 502 / 404 / 400 / 502 / 504 | Composio is down or slow, the toolkit is unknown, the request was refused, the quota is used up |
| `send_unclear` | 504 | A draft, `POST /api/orbi/send` or a message or post through `POST /api/orbi/plugins/run`: the connection broke off, timed out or ended in a server error (5xx) after the message was handed over, so it may have been sent. Check the Sent folder; an Orbi must not send it again |
| `mailbox_unclear` | 409 | A mail that names no mailbox while several are connected: nothing was sent. An Orbi names one with `--account ID`; a draft card then carries the mailbox in `sender` and can be sent. In a background turn (a routine) the answer is a draft card for the user instead of this error. Two accounts of one address are one mailbox |
| `mailbox_gone` | 502 | The mailbox a draft names is not connected any more. It never goes out from another one; the same address connected again works |
| `file_only_on_mac` | 409 | `GET /api/attachments/{id}`: the card only points at a file on the user's Mac |
| `check_image_only` | 409 | `POST /api/orbi/say` with a text and only check images (screenshots of the Orbi): nothing was posted, not even the text. `show:true` sends the picture as the result; else the text goes without files |
| `file_already_shown` | 409 | `POST /api/orbi/say` with a text and only files the chat shows already (same content): nothing was posted. `show:true` sends them on purpose, also under a new name |
| `run_unclear` | 504 | `POST /api/orbi/plugins/run`: a payment broke off the same way and may have gone through. Look first, do not run it again |
| `not_saved` | 500 | `POST /api/orbi/say` or a card: the message could not be saved (a full disk) and is not in the chat. Send the same text again |
| `turn_over` / `orbi_deleted` | 409 | `POST /api/orbi/ask`: the asking turn was just stopped, or the asked Orbi is being deleted. Nothing was asked |
| `composio_wrapper_refused` | 400 | `COMPOSIO_*` tools and the toolkit `composio` run other tools by name and are refused |
| `nudge_only_reads` | 403 | In a check-in, and in what it handed on, an Orbi may only look, ask and note a one-time reminder (ADR 40) |
| `plugin_needs_own_app` / `no_sign_in_link` / `account_not_found` / `unknown_orbi` | 400 / 502 / 400 / 400 | A plugin needs its own provider app; Composio gave no sign-in link; the account is not this plugin's |
| `mcp_name_invalid` / `https_required` / `command_required` / `header_invalid` / `name_taken` | 400 / 409 | An MCP server entry is not valid (a name has no `__`, no `_` at the end and is not `composio`); `name_taken` also answers `POST`/`PATCH /api/secrets` when another vault entry has the name |
| `vault_url_invalid` / `vault_totp_invalid` | 400 | `POST`/`PATCH /api/secrets`: a new website address or authenticator key of a login is not usable |
| `mcp_failed` / `mcp_tool_failed` | 502 | The MCP server or its tool failed |
| `mac_full` | 507 | `POST /mac/push` with a file over 10 MB that would leave less than 5 GB free on the Mac |
| `mac_busy` | 409 | `botctl mac ui` tool call while another Orbi called the Mac UI less than a minute ago |
| `use_mac_steps` | 403 | `botctl mac ui call` of a tool that runs several actions at once (`run_steps`, `run_script`, `replay_trajectory`): the server judges every step by itself, so they go through `botctl mac steps`. `botctl mac ui tools` does not list them and refuses to describe them the same way |
| `use_mac_run` | 403 | `botctl mac ui call` of an action in a terminal, where any key can run a command. No approval opens it; commands go through `botctl mac run` |
| `name_mac_window` | 403 | `botctl mac ui call` that types or presses keys without a `pid` or `window_id` the Mac knows: it would go to whatever program is in front |
| `mac_changed` | 409 | The user took a while to answer the card of a Mac action, and the element or the window it was about is no longer there, or another text stands in the field it would send. Nothing was clicked; look again first |
| `relayed_private` | 403 | A turn that works for another Orbi called a private route (Mac, Brain folder, secrets, plugins, another chat's history) or wanted to save a routine, or to make or change an Orbi or a group. One approval card went to the worker's own chat; the Orbi answers its asker "blockiert" (ADR 16) |
| `no_running_turn` | 403 | A private route (Mac, Brain folder, secrets, plugins, chat history, saving a routine, making or changing an Orbi or a group) was called while the Orbi has no running turn |
| `speech_off` | 503 | Speech input is not set up |
| `brain_pick_open` | 409 | `POST /api/brain/pick` while its folder dialog is already open on the Mac |
| `brain_offline` | 503 | A Brain call or `POST /api/brain/pick` needs the Mac and none is connected (or the connection broke during the call). There is no fallback to memory when a folder is set ([ADR 28](adr/0028-brain-folder.md)) |
| `brain_folder_missing` | 404 | The Mac is connected, but the Brain folder in `settings.brain` is gone; the message names the path |
| `brain_folder_unreadable` | 403 | The Brain folder exists, but macOS does not let the app read it (it may need Full Disk Access) |
| `brain_too_large` | 413 | `read` of a folder note over 60 KB without `heading`, or a section that is still too long: the bridge passes at most 64 KB per read |
| `brain_not_found` / `brain_heading_not_found` | 404 | `read` or `append` named a file that does not exist (in memory mode: anything but `MEMORY.md` and `USER.md`); `read` named a heading the file does not have |
| `brain_exists` | 409 | `write` with `mode:"create"` for a file that already exists |
| `brain_hidden_values` | 409 | `write` with `mode:"replace"` whose text holds a hidden value (`••••••`) in place of the real words of the note |
| `brain_use_botctl` | 409 | `POST /mac/run` or `POST /mac/push` would write a Markdown note (`.md`) into the connected Brain folder (`settings.brain`): refused before any card; other files (a PDF, a picture) may still go there. Notes there change only through `POST /api/orbi/brain/write`, where `replace` keeps a backup. The Mac decides by the real path of each target's nearest existing folder; when it does not answer the check (a timeout, a shell error), the write is judged by its text as below. Reads and appends (`>>`, `tee -a`) are not checked. A glob (`*`, `?`, `[…]`) in a target is expanded by the Mac, so only the files a command writes count: `cp ~/Brain/*.md ~/Export/` reads the folder and runs, `cp ~/Downloads/*.pdf ~/Brain/` too, `cd ~ && sed -i '' s/a/b/ Brain/*.md` is refused. A write whose targets still cannot be read (a variable, a command substitution, `{` or `}` in a name) is refused when the command, its `cwd` or the pushed `.md` path names the folder (its last folder name after a `/`, or a relative word that starts with it and goes on with a `/`; quotes and case ignored). Not seen: writes by scripting languages (`perl -i`, `python`, `ed`, `osascript`) and folders copied in whole (`rsync`, `cp -R`); moving a note inside the folder is refused too |
| `brain_memory_mode` | 409 | `write` without a Brain folder: the Orbi keeps knowledge in its memory (`MEMORY.md`) as before; also `GET /api/brain/notes` and `GET /api/brain/note` without a folder |
| `brain_bad_path` | 400 | A Brain path is empty, absolute, starts with `~`, has a `..` segment, does not end in `.md`, or leaves the folder through a symlink |
| `rate_limited` | 429 | See the table above |

## Auth

- `GET /healthz` is always open and returns HTTP 200, for example
  `{"ok":true,"version":"0.3.6","setupDone":true,"ready":true}`.
  `ok` means the HTTP server is responding. `version` is the server package version.
  `setupDone` is the persisted onboarding flag from `/api/settings`. `ready` also
  requires the installer's local `setup.json` to be absent (no background setup)
  or to report `state` `"ready"` (sandbox image built; Orbis can work) or `"done"`. An unreadable or malformed status keeps readiness
  false. The probe does not run Docker, harness, credential or connectivity checks.
- Every user route and the web UI need a login ([ADR 35](adr/0035-orbitbot-is-the-users.md)): the login key of
  the server (`DATA_DIR/login.key`, 64 hex digits, made at the first start) or `AUTH_PASSWORD`. Both go as HTTP Basic auth
  with any user name; the key also as the cookie `orbitbot_login`, which the Mac app sets for its own window.
- Without `AUTH_PASSWORD` the server binds only to loopback and applies a Host allowlist
  against DNS rebinding: `127.0.0.1`, `localhost` or `[::1]` with any port, because the
  Mac app's tunnel may use another local port.
- Ten wrong passwords within a minute from one sender lock that sender out until the minute is over
  (`429 rate_limited`, before anything is compared). The sender is the last address in `X-Forwarded-For`, which Caddy
  writes; without the header all local callers are one sender. A request without a password never counts, and the
  login key is never locked.
- `POST /login` (form field `key`) answers `303` with the cookie. It exists for the window of the Mac app, which shows no
  password prompt: `GET /` through the tunnel answers it with `401` and a form when it has no login, because the app could
  not read the key or is older than the server. Any other browser gets `403`, because a cookie of
  `127.0.0.1` would also go to every other local server.
- `GET /login?challenge=<32 to 128 hex digits>` needs no login and answers only a loopback Host (else `403`):
  `{"keyFile":"<path of login.key on the server>","proof":"<hex>"}`. `proof` is the HMAC-SHA1 of
  `orbitbot-login:<challenge>` with the login key as its key. The Mac app reads that file over SSH and recognises the right
  key without sending it. A malformed challenge is `400`; without one the answer is a redirect to `/`.
- A request that changes something (any method except `GET`, `HEAD`, `OPTIONS`) is refused
  with `403 "Cross-site request refused"` when the browser marks it as coming from another
  site (`Sec-Fetch-Site` other than `same-origin`/`none`) or its `Origin` is not this
  server's own host. Requests without these headers (curl, `botctl`, the Mac app) are not
  affected.
- `/api/orbi/*` accepts only the current run's `Authorization: Bearer
  <ORBITBOT_TOKEN>`. With `COMPUTER=mac` the token is not in the environment: `botctl` reads it from the file
  `ORBITBOT_TOKEN_FILE` names. That token opens no user route. Docker's socket and SSH's reverse
  tunnel serve only this Orbi API. An Orbi reaches user routes only through the bridge
  `/api/orbi/app/*` ([ADR 24](adr/0024-orbis-use-the-app.md)), which checks the route's class first.
  A route that needs a card shows one plain sentence in the app language with names instead of ids
  ("Löscht den Orbi Mia"); the exact call (method, path, body) is the card's `detail`.
- `POST /hooks/routines/:id` is outside user login and requires its own routine bearer
  key. After 10 wrong keys within a minute for one routine, every further wrong key for it
  answers `429 rate_limited` until the minute is over. The right key always works.

## State, models and Orbis

| Method and path | Body / query | Response |
| --- | --- | --- |
| `GET /` and `/assets/*` | | Embedded web UI (the old Orbit app's screens, step 4) that uses this API |
| `GET /api/state` | | `{me:{name}, harnesses, defaultHarness, computer, can, browser, browserMissing, speech, updateWaits, tz, bots:[Bot]}`. `updateWaits` is `null`, or `{freeGb, needGb}` while the daily update of the programs waits for room on the disk. `computer` is `local`, `ssh`, `docker` or `mac`; `can` says what that computer can do (below). `tz` is the server's `TZ` (empty when unset), the default for schedules without a zone. |
| `GET /api/events` | Optional header `Last-Event-ID`, or `?after=<id>` for a stream the page opens anew (the header wins) | SSE stream, see below |
| `GET /api/harnesses/:name/models?botId=<id>` | Optional Orbi selects its harness login | `{harness, models:[{id,label,efforts,aliases?}], fast, error?}` |
| `GET /api/bots` | | `[Bot]` |
| `POST /api/bots` | `{name, job?, harness?, model?, effort?, primary?, confirm?, approvalMode?}` | `201` Bot and a `[first run]` wake (held until setup is done, see `setupDone`); without `approvalMode` it copies the setting |
| `PATCH /api/bots/:id` | Any of `name, job, harness, model, effort, fast, primary, approvalMode` (`approvalMode` sets `approvalModeOwn`; `null` takes the Orbi back to the default); optional `version`, transfer `confirm:true` | Bot; `409` for stale version, a name in use or unconfirmed role transfer; `400 approval_mode_invalid`. Another `harness` or `model` ends a usage-limit hold at once |
| `DELETE /api/bots/:id` | | `{ok}`; any Orbi, including the primary, may be deleted. What the user sent to a group that stays goes to its next member (`botId` of the attachment); when the disk has no room for that, nothing is deleted (`500`). Its open plan in a group where nobody works ends. The memory summary goes with it (see `GET /api/memory/summary`), and so do its orders: when another Orbi deletes it (`botctl orbi remove`, `botctl app DELETE`) while one is `paying`, `waiting_3ds` or `unknown`, a line in the chat of that Orbi names the shop |

`can` is `{liveScreen, teach, pay, speech, commandServers, browser}` ([ADR 38](adr/0038-straight-on-the-mac.md)). It says what
the kind of computer allows, not whether it is set up: `browser` and `speech` next to it say that. `liveScreen`: the user can
watch and use its screen. `teach`: the user can show an Orbi a task there. `pay`: `card` when the server types the card into
the shop's checkout, `self` when the user pays there himself. `speech`: speech input can be installed. `commandServers`:
plugins may start a program next to the server. `browser`: an Orbi can have a browser of its own; straight on a Mac that is
true only while Google Chrome and its driver are there. `browserMissing` next to it says what is missing then: `chrome` (the
user installs it), `loading` (the server loads the driver itself) or `null`. A server before 0.5.12
sends no `can`.

### Straight on the Mac

With `COMPUTER=mac` ([ADR 38](adr/0038-straight-on-the-mac.md)) the server itself refuses what does not exist there, on the
user routes, the Orbi routes and `botctl app`. Removing something (`DELETE`) stays possible. On every other computer
nothing of this applies.

| What | Answer |
| --- | --- |
| `POST /api/mcp` with `kind:"command"`, and a command server that is stored already | `409 mac_no_command_servers`; a stored one never starts and has `connectionStatus:"none"` |
| Writing `/api/onepassword`; a stored token is not used | `409 mac_no_onepassword` |
| `POST /api/transcribe`, `POST /api/speech/install` | `409 mac_no_speech` |
| `/api/bots/{id}/screen`, `/takeover`, `POST /api/orbi/screen/check` | `409 mac_no_screen` |
| `POST /api/bots/{id}/teach`, `POST /api/orbi/teach` | `409 teach_needs_screen` |
| `POST /api/orbi/grants`, `POST /api/routines/{id}/grant`; an older grant pays nothing | `409 mac_no_grants` |
| Card data in `POST /api/orders/{id}/pay`; saving a `payment_card` (`/api/secrets`, a secure form) | `409 mac_pay_yourself` |

- **Token of a run**: `ORBITBOT_TOKEN_FILE` names a file in the Orbi's own folder (`run/<random>.token`, mode 0600). It is
  removed after the run, and at the next start after a crash.
- **Ways out of the sandbox**: the Mac app runs `POST /api/orbi/mac/run` and `push` in a sandbox that starts no other program,
  sends no script to one and changes no file that runs later. What needs more gets a card in `ask`; `auto` and `all` decide as [ADR 38](adr/0038-straight-on-the-mac.md) says:
  - `mac_escape:<reason>`, the strict card: `osascript`, `automator`, `shortcuts` and `open` with a target nobody can judge
    from the text (a script, a document, a folder, a variable), start items, timers and login items
    (`~/Library/LaunchAgents`, `launchctl`, `crontab`, `at`), files a new Terminal window runs (`.zshrc` and its like, `~/.ssh`),
    an open terminal (`tmux send-keys`, `ssh localhost`), and windows of the Terminal, the Finder, Shortcuts, Automator,
    Spotlight, System Settings or a code editor. No rule, no earlier card and no words of the user waive it (only the mode), `alwaysAllow`
    is false, and it is asked alone (never on a batch card).
  - `mac_app:<name>:<reason>`, a normal card: a plain `osascript` whose only targets are known apps without a way to run
    code (Notes, Calendar, Reminders, Mail, Music and the like), `open` with a web address, or a document in a named
    viewer, and typing into an app OrbitBot does not know. An "always allow" rule for its reason holds, and a yes covers the
    same app for the rest of the request. The command runs with `PATH=/usr/bin:/bin:/usr/sbin:/sbin`.

  Only after that yes the server sends `"escape": true` (`/mac/run`) or `escape=1` (`/mac/write`) to the bridge, for this one
  command. A command the sandbox stopped comes back with a hint in `stderr` how to get the card. `mac/steps` and
  `mac/operate` refuse windows of the strict card (`private`) and typing into unknown apps (`risky`).
- **OrbitBot's own data**: a shell command or file tool of an Orbi that names the server's data, the folder of another Orbi
  or their temporary folders is refused before any card, also through `~`, `..`, a pattern or other capital letters. On
  every kind of computer `~/.orbitbot-mac` counts as OrbitBot itself (`own_app`).
- **Environment of the server**: it refuses to start with `AUTH_PASSWORD` or `ORBITBOT_VAULT_KEY` in its environment, which
  every program of the user could read. With `ORBITBOT_EXIT_WITH_STDIN=1` it ends its runs, the programs of the Orbis and
  itself when its standard input ends, so it never outlives the Mac app.

Every Bot carries `approvalModeOwn` (read only): `true` when the user chose its mode by hand (`PATCH`), or a new Orbi got another mode than the default or was made by such an Orbi. A change of the default leaves it alone.

Every Bot and Group carries `engine` (read only): `{model, effort}` that runs for every order when no model is stored (the newest of the program, effort `medium` or its first) or when the stored one is another name of a model. `null`: the stored `model` runs, or the model list of the program is not known (yet) and the program decides.

Every Bot carries `approvalMode`: `ask` (every risky action makes a card, all nine reasons),
`auto` (everyday work runs; deleting for good, publishing, money and logins that leave the computer make a card; a small
reviewer model looks at messages, ways out of the sandbox and relayed work and refuses only what is clearly harmful and
unwanted, and the card also comes when it takes over 12 seconds, fails or answers anything unreadable, see
[ADR 33](adr/0033-approval-modes.md)) or `all` (no card, no reviewer). Money, `order:` and `grant:`
cards, "Erst fragen" rules and commands the server cannot read (`bash:unklar`, `mac_run:unklar`) get the card in every
mode; [ways out of the sandbox](#straight-on-the-mac) on a Mac (`mac_escape:`) only in `ask`. An Orbi created by another Orbi gets the stricter of its creator's
mode and the setting. A change is a profile change (the
`version` goes up, a `bot` event follows) and only the user makes it: `POST /api/orbi/bots`,
`PATCH /api/orbi/bots/:id` and `botctl app` answer `403 app_forbidden` to any body naming
`approvalMode`. What a mode allowed is a line in the Orbi's work log
([ADR 33](adr/0033-approval-modes.md)).

`null` or an empty string clears optional model/effort/job fields. Setup creates the
first Orbi as primary. A primary role is optional; transferring it from another Orbi
requires confirmation. Deletion stops work and removes local, Docker and SSH private
state. Model lookup failures return a non-empty `error` and an empty model list.
Cursor model variants are normalized into their supported effort choices.

## Direct chats, cards and computer lifecycle

| Method and path | Body / query | Response |
| --- | --- | --- |
| `GET /api/bots/:id/messages` | `before=<messageId>&limit=<1..500>&q=<text>` | One page, oldest first; defaults to newest 200 |
| `POST /api/bots/:id/messages` | `{text, replyTo?, attachments?, clientId?}`, `{text, answer:{messageId,option\|options}}` or `{answers:[{messageId,option\|options\|text\|confirm\|skip}]}` | `202` Message. Starts a turn or releases a waiting handoff. A stop command alone ("Stopp", "brich ab", "stop it now", at most 40 characters, no question) during a user turn is saved as done and stops the Orbi like `POST …/stop`; the same while a pause or a usage limit holds waiting work (`waiting:true`). A message written during a pause goes first after "Fortsetzen" and takes over the cut order. An unknown card or attachment id, or `answers` with `attachments` or `replyTo`, returns `400` and leaves pending approvals open. |
| `POST /api/bots/:id/retry` | `{messageId}` of an error line (`card.kind:"error"`) | `200 {ok:true}`: the turn that failed runs again (same message, its routine run opens again; like a turn resumed after a restart it waives no card). `409 retry_not_possible` unless that line is the Orbi's newest failure, was not retried yet (`card.retried`), and the Orbi neither works nor has work waiting; a failed delegated job cannot be retried. While the first setup of the server counts as `failed`, it starts that again first, like `POST /api/setup/retry` (`409 setup_retry_unavailable` included), and the turn waits for it. Never through `botctl app` |
| `GET /api/bots/:id/log?limit=<1..500>` | | Newest work-log entries `[{at,text}]`; default limit 50 (`GET /api/orbi/log`: 20) |
| `POST /api/bots/:id/read` | | `{ok}`: the user opened the chat; its `unread` goes back to 0 (a `bot` event follows) |
| `POST /api/bots/:id/stop` | | `{ok,stopped,droppedQueued}`; chat confirmation follows process exit. The open approval cards of the Orbi close (not those of a purchase or a buying limit) and a lesson on the live screen ends without a turn. An order the server has not clicked yet (`approved`) becomes `cancelled`; while the user pays, or after that click, the Orbi stays paused and a line in the chat says so. Open delegations to the Orbi end as `cancelled` (the askers are told). What it delegated for the stopped work is cancelled down the whole chain and the line in both chats says so; handoffs of earlier jobs go on, and so do their waiting answers. When nothing runs or waits, the newest handoff ends |
| `POST /api/delegations/:id/stop` | | `{ok,stopped}`: exactly this handoff ends, with everything below it; `stopped:false` when it was over. The asker is told only when a job of its own waits for the answer. `404` for an unknown id; through `botctl app` only for a handoff the Orbi made itself |
| `POST /api/bots/:id/pause` | `{paused:boolean}` | `{ok,paused}`; `payment_running` 409 when resuming while the server fills a checkout (also when a lesson would start during a payment); resume continues the cut work (the order, a routine, a `[task done]` or event turn; from the task note if there is one) and ends a takeover. The end of a payment lifts only the payment's own pause, never this one. Pausing ends open delegations to the Orbi as `cancelled` |
| `GET /api/delegations?limit=<1..1000>` | | `[Delegation]`, newest first (default 100). Through `botctl app` only the calling Orbi's own delegations in both directions, like `botctl delegations` |
| `GET /api/pairs/:a/:b` | | `{a,b,handoffs:[Handoff]}`: every handoff between the two Orbis in both directions, oldest first (at most the newest 300). A `Handoff` is the one the chat line carries (`id`, `rootId`, `fromBot`, `toBot`, `say`, `brief`, `reply`, `state`, `reason`, `createdAt`, `finishedAt`, `notes[{text,at,delivered}]`, `files`, `approval`): brief and answer are cleaned (no answer-format frame, no file list). The pair page (`#pair=a,b`) lays it out as one conversation: the brief is a bubble of `fromBot`, the answer one of `toBot`, corrections are further bubbles of `fromBot`. Same result whichever Orbi is named first; `404` for an unknown Orbi. Through `botctl app` only for one of the two Orbis (any other Orbi gets `403 app_forbidden`); like reading the own chat it needs a running turn (`403 no_running_turn`), and a relayed turn gets the relay card "… meine Nachrichten mit {Orbi} lese" (action `pair`, D20) |
| `GET /api/turns/:turn/steps` | `:turn` is the id of the message that started the turn (`steps.turn`, `status.turn`) | `{turn, steps:[Step], summary}`; `Step` is `{position,label,kind,attachmentId,file,startedAt,endedAt,failed}`; `label` is the live line's plain sentence (masked, never a tool call), `kind` is `tool`, `image` or `topic` (what the Orbi said it is doing with `botctl task now`; the steps after it belong under it); an `image` step is a check image (D8) and its `file` is `{id,name,mediaType,size}` once the picture has a file in the chat's attachments (`null` before), else `null`. `summary` is `{turn,count,ms}` (only `tool` steps are counted) or `null` when the turn did no work. At most 500 steps per turn; the same sentence twice in a row is one step (D5) |
| `GET /api/bots/:id/screen` | WebSocket upgrade with same-origin `Origin` | VNC byte stream for Docker or a dedicated SSH-Mac connection; a stopped container of the Orbi is started first, and one that was cleared away is made anew (not for an Orbi that never worked) |
| `POST /api/bots/:id/takeover` | `{on:boolean}` | `{ok,takeover}`; `true` pauses the Orbi and sets `takeover` on its Bot (every window sees it, also after a reload); `false` reuses a continuation or queues one `[event]` and settles an open handoff |
| `GET,POST /api/orbi/task/note` | `{goal?,done?,next?,clear?}` or `{now}` | Current `TaskNote` or `null`; `botctl task note`. `{now}` (`botctl task now "…"`) leaves the note alone and gives the live line its sentence; answers `{shown}`, `false` when the sentence is dropped: not 8 to 90 characters in first person, anything like a path, address, code, secret or command, a report of what is done, or the words of the run's last message ([ADR 44](adr/0044-the-live-line-says-what-it-is-about.md)) |
| `POST /api/bots/:id/reset` | | `{ok,wiped:false}`; `409` while working; a pause and a usage limit stay, here and with `wipe` |
| `POST /api/bots/:id/wipe` | | `{ok,wiped:true}`; `409` while working. `MEMORY.md` and the files of the chats (`attachments`) stay |

**Sending and retrying user messages.** Both direct and group chats accept a file without
a caption. Send `{"text":"","attachments":["<attachmentId>"]}`. Keep the `text` field.
An empty string requires at least one valid [attachment](#attachments).

For an ordinary user message, choose a fresh optional `clientId` matching `[a-zA-Z0-9_-]{1,80}`
(ASCII only, otherwise `400 bad_request`). Retry the same send with the same key. The server
returns `202` with the original message id without starting another turn or group discussion,
even for concurrent retries or after a restart. A saved message whose turn never started
because the request failed is queued by the retry. The server stores a fingerprint of the
text (trimmed), `replyTo`, `attachments`, `answer` and `answers` with the key. A retry with
the same key but other content returns `409` with code `client_id_reused`, so changing the
content needs a new key. The message carries its `clientId` in the message list and on the
live stream, so a client whose answer was lost finds its own send. Clearing the chat removes its keys. Omitting the key or sending `null` disables
deduplication. This guarantee covers ordinary messages, including replies and uploads, and
card answers: the picked option is saved in the same write as the answer, so a retry of a
card answer succeeds instead of returning `409 already_answered`.

To page backwards, pass the first returned message id as `before`. `q` searches the
complete direct history. A card answer must name a card in the same chat, a valid
option index and text exactly equal to that option. A `multi` card takes
`answer.options:[i,…]` instead (at least one valid, no duplicates; `text` is the chosen
options joined by `, ` in that order) and stores the array in `picked`. A second answer returns `409`, also when two windows answer at the same moment (exactly one succeeds). `answers` takes no `attachments` or `replyTo`, and the answer to a handoff card takes no `attachments` (`400` instead of silently dropping them).
An answer to a handoff card nobody waits for any more starts a turn and has the card as its `replyTo`.
Approval and handoff cards made in a delegated task carry its id as `delegation`.
`answers` answers several question cards in one message: the server checks all of them
first, writes the text itself, and stores `picked`, `answer` or `skipped` plus
`answeredBy` (the new message id) on each card; the app shows that message only inside
the card.
An `answers` entry for a multiple-choice card may carry `options` and `text` together (ticked
options plus a typed answer); a yes/no card (no options, no typed answer) takes `confirm:true`
(“Ja”) or `skip` (“Nein”). `text` is refused (`400`) on a card with `allowCustom:false`, `skip` on
one with `allowSkip:false`.
`POST /question` (`botctl question`, Orbi API) takes one question or `{questions:[…]}` (1–10, shown
as one card to click through). A question is `{title|question, options?, recommended?,
selectionMode?|multi?, allowCustom?, allowSkip?}`; options are strings or `{label, description?}`,
2–9 of them, or none for a yes/no card (`allowCustom:true` without options: a typed answer only).
A valid recommendation is moved to option 0.
`POST /say` (with `final:true`) and `POST /show` take `next`, a question of the same shape with 2 or
3 single-choice options: the card "how do we go on", added under the result in the same call
(`botctl … --next`); it always takes a typed answer and can be skipped. The server adds it only in
the Orbi's own chat, in a turn that goes back to an order of the user, after a larger result there
since the user's last message (a file, also one only named as `datei:`, at least 300 characters or a
result card), never after a result with buttons of its own (products, cart, order, flights, hotels,
places, table reservation, approval, draft, pay card, secure form, connect) and only while no card
waits there. The result is posted either way; the reply carries `next: "shown"` or the reason.
`POST /question` refuses `next` (`400`). A later question or handoff, or a later `POST /show` of a result with
buttons of its own in the same stretch, marks it `skipped`. It is never a check-in occasion, notification or "waiting for you".
An `answers` request that only skips `next` cards stores `skipped` and answers `202` with the card
message itself: no new message, no turn. Handoffs
return done/declined to a waiting `botctl`, or deliver a late answer as a new turn.

Outbound drafts are direct-chat cards. `PATCH /api/drafts/:id` changes `channel`,
`recipients`, `subject`, `body` or `attachments` (a list of attachment ids of the same Orbi's
chat, at most 10: the user can remove files from an open card or add ones already uploaded;
an unknown or foreign id is `400 draft_attachment_unknown`); `POST /api/drafts/:id/send` sends through the stored
plugin action; `DELETE /api/drafts/:id` discards. These user routes are the only way to
send a card. `extraArguments` `[{name,value}]` on the card lists every argument the plugin
action sends that no card field shows. `attachments` `[{id,name,mediaType,size}]` on the card
lists the files that go out with it (omitted when empty); the server resolves them from the ids,
never from a name or size in a request. They are put into the tool's own file argument (the
`file_uploadable` property of its Composio schema) only when the card is sent, after uploading
each file to Composio; an Orbi can never fill that argument itself. A tool without such an
argument fails with `400 draft_attachments_unsupported` (nothing is sent), a lost file with
`404 draft_attachment_missing`, one that was changed after it was attached with `409 draft_attachment_changed`, and a failed upload with `502 draft_attachment_upload_failed`. A
send with files waits as a card for the user's click, unless the Orbi's approval mode allows it (see below). `POST /api/drafts/:id/send` answers `404` for an unknown draft, `409` for one that was already sent, discarded or is being sent, and `502` when the plugin failed. Its status is `draft`, `sending`, `sent`, `discarded`, `error` or `replaced` (a newer draft to the same real recipients through the same plugin action took its place, with the same subject or, without a subject, from the same turn; the user did not change it, it is hidden and answers `409` like a sent one). A send cut off by a restart becomes `error` with "Unklar, ob gesendet …"; it is never sent again by itself. An Orbi
creates one with `POST /api/orbi/draft`. `POST /api/orbi/send` sends only when the user's
current request explicitly covers that send and its recipients, or when the Orbi's
`approvalMode` allows it (`auto` after the reviewer, `all` always, also from routine and
background turns, with files and as a public post, [ADR 33](adr/0033-approval-modes.md));
otherwise it creates the same draft. A reply to a mail stays a draft in every mode, also through
`POST /api/orbi/plugins/run` and a connector call in the hook (a mail tool with `reply` in its
name or a thread or message id). So does a send no
connected account can carry out, and an "Erst fragen" rule keeps the draft in every mode. Connector send
hooks follow the same rule. `botctl approve --reason nachricht` is for a message the Orbi sends itself (a click in
the browser, such as WhatsApp Web): it gets a normal approval card, never a draft. An unavailable plugin
leaves the card unsent and reports an error.
An email draft without a plugin action (`delivery` null, channel containing "mail") is sent through the connected Outlook account, else Gmail (`OUTLOOK_SEND_EMAIL` / `GMAIL_SEND_EMAIL`), with arguments built only from the card's fields; with neither connected the send fails with `502 no_sender`.

Reset recreates a Docker sandbox from the current image while retaining workspace,
browser and logins. Wipe additionally clears that state and the harness session.
Chats, memory, routines and work logs remain. On local/SSH computers there is no
container to recreate; wipe clears private Orbi state but never a shared workspace.

## Routines and check-ins

| Method and path | Body | Response |
| --- | --- | --- |
| `GET /api/bots/:id/routines` | | `[Routine]`, including user-only webhook keys |
| `POST /api/bots/:id/routines` | `{name,instruction,cron}`, `{name,instruction,at}` or `{name,instruction,webhook:true}` (only a webhook starts it, `cron` is `""`); optional `enabled,catchUp,webhook,groupId,report,model,check,next` | `201` Routine; `400 routine_incomplete` without `cron`, `at` or `webhook` |
| `PATCH /api/routines/:id` | Any of `name,cron,at,instruction,enabled,catchUp,webhook,groupId,report,model,check,next` | Routine; `400 routine_incomplete` when nothing would start it any more (no schedule, trigger or webhook); `400 at_in_past` for `enabled:true` on a one-time routine that ran or whose moment passed, unless a new `at` comes along (or it has a webhook). A new `cron` or `at` without `enabled` switches such a routine on again. `enabled:false` also ends runs of the clock that still wait for their turn |
| `DELETE /api/routines/:id` | | `{ok}`; runs that still wait for their turn end too, whatever started them |
| `POST /api/routines/:id/run` | | “Jetzt ausführen” returns `{ok,messageId}` and starts one background run (`manual`), including for a watch. It preserves `lastRunAt` and the schedule, including a one-time run. A purchase grant cannot apply. `409 routine_running` means a run is queued or running. `409 group_working` means the group is busy. Mail routines return `400 mail_trigger_invalid`. Use [mail polling](#mail-triggers) instead. Only `ORBITBOT_TEST_MODE=1` enables `?testTrigger=schedule` for testing, and never for an Orbi's call through `botctl app`. |
| `GET /api/routines/:id/runs` | | Last 20 `[RoutineRun]`, newest first, and the last one that worked when all of them failed |
| `GET /api/checkin` | | `{enabled}`: the switch "Proaktiv" |
| `PUT /api/checkin` | `{enabled}` | Updated check-in; a `cron` field is rejected with `400` |
| `POST /hooks/routines/:id` | `Authorization: Bearer <webhookKey>`; optional JSON body | `202 {ok,messageId}`; `401` for a wrong key; `429` for a wrong key after 10 of them in a minute (the right key still works); `409` while the routine is paused or its group is working (`group_working`) |

Recurring `cron` has five fields. Prefix them with `CRON_TZ=<IANA zone>` to keep a device's
wall time, for example `CRON_TZ=Europe/Berlin 0 9 * * 1-5`. A bare schedule uses server time.
With `COMPUTER=mac` server time follows the zone of the Mac. When it changes, bare schedules get the `CRON_TZ` of the zone before.
The clock skips a missing minute at the spring change and uses the first occurrence of a
repeated minute in autumn. An unavailable zone or impossible schedule returns `400 schedule_invalid`.
One-time `at` accepts a future RFC 3339 timestamp with offset or `YYYY-MM-DD HH:MM` in server
time. `nextRunAt` is milliseconds since epoch or `null`. The app displays run times in device
time and identifies the original zone when it differs. When the device and server zones differ,
the editor sends new recurring schedules with the device's `CRON_TZ` and one-time schedules
as UTC timestamps. After downtime (more than 90 seconds) `catchUp:true` runs one missed turn and false records a skip; a run
missed in a shorter gap starts late. While a run of a direct-chat routine has not finished, the clock queues no
second one (also while the Orbi is paused or at its usage limit) and records `busy`.
At the limit or signed out a plain reminder arrives with its words, without a program. Other work of the clock says once
that it comes later; what failed signed out runs once more after the next sign-in, or is only named when it is outdated. A webhook body
is passed to the run inside `<untrusted_data_webhook>`, which the payload cannot close
itself. Paused routines reject webhooks.

`report` says when a run writes ([ADR 39](adr/0039-routines-that-look-first.md)): `"always"` (every run ends with a
message; one that says nothing is asked once more, then the run is an `error` with a line in the chat), `"news"` (only
when there is something new) or `"open"` (the Orbi decides; stored for a new routine without a choice). The server never
reads it from the words of a routine. `null` is a routine from before 0.5.12 that nobody chose for: it reports as
in 0.5.11. `reports` in the answer is what holds: `always`, `news` (also with a script), `open` or `null`. A run without news
ends as `quiet`: its start line
is hidden (`cardAnswer`, in groups the row too) and only the history shows it. After a run by hand the line stays with
`card.quiet`. An error is never silent, also when the Orbi writes the word for silence next to it.

`model` is the routine's own `{harness,model,effort}` or `null` for the one of the Orbi. In a request `harness` defaults
to the Orbi's program, and `model` and `effort` to the program's own; a change keeps the program and model it does not name, and the effort while the model stays. The server checks it against the program's list
(`400 routine_model_invalid`, also for a group routine). Such a routine runs in a session of its own.

`check` is `{script,last}` or `null`: a shell script that looks before each run of the schedule. In a request it is the
text of the script (at most 8 KB) or `null`. What it prints is the news and goes into the run as `<untrusted_data_check>`;
without output the run ends as `quiet` and no model runs. `$STATE` names a file whose content the next look finds again.
`last` is `{at,result,text}` with `result` `news`, `nothing` or `error`. A script that would need an approval, calls
`botctl`, a model, another computer or `git push`, or belongs to a routine with a trigger, a single run (`at`) or
`report:"always"` is refused (`400 routine_check_invalid`); a new `at` takes the script away. It runs with `-e` and
`pipefail`: a command that fails, or an error text without any output, is a failed look. That starts the run anyway, after
three such runs at most once in 20 hours, whatever the script found in between (a week without one or another script starts
the count again). After three failures in a row the chat hears of it from the server, with the reason, at most once a week, and then once when
it works again; a text of that run that only tells of the failure is not posted (`say` answers `sent:false`). `POST /api/orbi/routines/:id/check`
(`botctl routine check`) tries it: `{news,state}` or `{error,hint}`, nothing is saved.

`next` is a list of up to three `{botId,brief}` (`[]` or `null` in a request: none; `botId` may be a name). When a run has a
result (all it wrote and sent to the user), the first of them gets it as a delegation, the next one gets that answer, and the last answer becomes a message in
the chat of its Orbi. Until then the run is `queued`; `note` names who works. An Orbi that is gone or paused ends it as
`error`; the chat says a reason once, not at every run. A group routine, an Orbi that does not exist
or follows itself, and a missing `brief` are refused (`400 routine_next_invalid`).

`groupId` is a group the Orbi belongs to (else `400`) or `null` for its own chat; Orbis cannot
set it. A run then starts a group discussion as background work ([ADR 21](adr/0021-group-routines.md)),
and its `messageId` is the GroupMessage. The run stays open through follow-up turns.
When the group is busy, a recurring clock run records `busy` and a one-time run stays due
for the next tick. Members the user paused take no part and make up for nothing later; one paused in the middle leaves
the run. While all are paused, the run is recorded as `skipped` with a `note`. Deleting the group or removing the Orbi from it sets `groupId` back to `null`.

A check-in wakes only the current primary Orbi, and only when the server found an occasion ([ADR 40](adr/0040-nudges-instead-of-check-ins.md)): an open question, stalled work, a failed routine, an order that is late, an appointment tomorrow, or calendar, mail, task and message apps that are connected (looked at twice a day at most). During it, and in the jobs and reminders that come from it, every `/api/orbi` route answers `403` (`nudge_only_reads`) except `GET`, `say`, `question`, `show`, `attachments`, `check-images`, `task/note`, `brain/search`, `brain/read`, `ask`, `plugins/run` for a tool that only reads, `routines` for a one-time reminder between 08:00 and 21:00, and `check-tool`, which allows only looking. The wake is invisible: its `checkin` message is never in `GET …/messages`, search or live events, and while a check-in run is the only turn the Orbi has `working:false` (no status). Only what the Orbi says or asks is shown; a user turn queued behind it shows the normal working state. Routine output that sends or
publishes something still needs an approval.
## Groups and shared skills

| Method and path | Body | Response |
| --- | --- | --- |
| `GET /api/groups` | | `[Group]` |
| `POST /api/groups` | `{name,members:[2–6 Orbi ids],instruction?,welcome?}` | `201` Group; with `welcome:true` (the app sends it) the members introduce themselves and the lead asks the first questions |
| `PATCH /api/groups/:id` | `name?`, replacement `members?`, `harness?`, `model?`, `effort?`, `instruction?` (at most 4000 characters, else `400`; `""` or `null` removes it) | Group; the model is what all members run with in this group only |
| `POST /api/groups/:id/stop` | | `{ok}`; ends the discussion and stops only the members' turns for this group |
| `DELETE /api/groups/:id` | | `{ok}` |
| `GET /api/groups/:id/attachments` | | `[Attachment]`, newest first: the files the messages of this group show, the user's and the members'. A deleted file is not in it |
| `POST /api/groups/:id/read` | | `{ok}`: the user opened the group chat; its `unread` goes back to 0 (a `group` event follows) |
| `GET /api/groups/:id/messages` | `before=<messageId>&limit=<1..500>` | One page of `[GroupMessage]`, oldest first; defaults to the newest 200. To page backwards pass the first returned id as `before` |
| `POST /api/groups/:id/messages` | `{text,replyTo?,attachments?,clientId?}` or `{answers:[{messageId,option\|options\|text\|confirm\|skip}],clientId?}` | `202` GroupMessage. The server answers status questions itself (see Missions). A new message to a group with no members returns `409 group_empty`. |

| Method and path | Body | Response |
| --- | --- | --- |
| `GET /api/skills` | | `[{name,title?,description}]` |
| `POST /api/skills` | `{name,title?,description,body}` | `201`; adds or replaces that skill (from an Orbi in a relayed turn, a new one needs the user's card, [ADR 16](adr/0016-one-approval-per-request.md)). `title` (up to 60 characters) is the name as the user typed it; without it an existing title stays |
| `GET /api/skills/:name` | | `{name,title?,description,body}` |
| `DELETE /api/skills/:name` | | `{ok}` |

**Group discussions.** Mentions and replies address specific members. A plain message wakes
everyone. Group turns share the limit on runs at once (`GET /api/run-limit`) with direct and delegated work. Members may
stay silent. Each speaker's messages appear in chronological order. A single addressed member
is the voice, otherwise the first speaker claims it. The voice can sum up once, with the lead
as fallback. Reactions run in sequence, up to two per member. The discussion limits are 24
successive rounds and 48 individual turns ([ADR 20](adr/0020-group-conversations.md)).
Human handoffs and approvals stay in direct chats. A question card (`POST /question`) of a group turn stands in the group:
a GroupMessage of the asker with the question as `text` and the card in `card`. `{answers:[…]}` answers the cards of one member
in one send, as in a direct chat: the reply is the first card with its answer, no message of the user is added, the
answer joins the card's `text` and only the asker gets a turn, in the discussion it asked in. A second answer returns
`409 already_answered`, one to a member that left the group `409 asker_left`. A message of the user closes the open cards of
the members it wakes (`card.closedBy`, the id of that message). One to nobody in particular wakes only the members whose
cards wait since the user last wrote, unless it asks everyone. While a card waits, no other member
reacts, sums up or is reminded. The same question of two members is shown once: the second `POST /question` returns
`409 job_check`, also once when another member asks something else or answered already. A label with the speaker's own name in front of a text is taken
off, and a member removed while it works posts nothing more.

Each member may post four ordinary `interim` messages per user request. Further interims return
`200 {ok,held:true,reason:"budget",message}`. Files and `final` replies can still go through.
A second text-only final of the same turn replaces that member's previous final until the user writes again;
one of a later turn with other content is a new message.
Introductions and routine discussions have no user request budget.

Skill names have
1–40 lowercase letters, digits or dashes; every Orbi sees names/descriptions in its
system prompt and loads a body with `botctl skill`.

## Program sign-in

| Method and path | Body | Response |
| --- | --- | --- |
| `GET /api/harnesses/auth` | – | `{harnesses:[{id,state:"ok"\|"login"\|"missing"\|"unknown",reason?,verifyUrl?,expiresAt?,canLogin,account?,keyLabel,keySet,keyMasked?,via?,keyInvalid?,reasonText?,installing?,progress?}]}` (always lists claude, codex, cursor, antigravity); `installing:true` on a missing program that is being loaded right now, whoever started it, with `progress` (0–1) once known; both are live also with `?known=1`; `reason:"expired"` when a real run failed with an expired login or Claude Code gave up a login it had; `state:"unknown"` with `reason:"no_answer"` when the program could not be asked (Docker is down or did not answer in time), which says nothing about its login; `reason:"verify"` (Antigravity) when the sign-in worked but Google holds the account back until it is verified there, with `verifyUrl` (only a link on `https://accounts.google.com/`) when Google gave one; `account:{email?,plan?,organization?,method?}` holds plain facts of the stored login, read from the server's login home only and never a token, for Claude Code from its own `claude auth status` (`method`: `claude`, `token` for a long-lived Claude account token, stored by an older version or by the sign-in with `COMPUTER=mac`, `chatgpt`, `apikey`, `google`, `sso`); it is left out when another API key is in use; a program with its own API key counts as `ok` with `via:"key"`, unless a run was rejected: then it stays `login` with `keyInvalid:true` and `reasonText:"Schlüssel abgelehnt"` until a new key is saved; such an account token counts as `ok` with `via:"token"` and `keySet:false` until the next sign-in or sign-out (with `COMPUTER=mac` without e-mail, plan or organisation, with `expiresAt` in ms, and as `reason:"expired"` after that date); `keyMasked` shows only the first and last four characters. Through `botctl app` the answer has no `account`, `keyMasked` or `verifyUrl`: they are for the user's "Verwalten" panel, an Orbi only learns whether a program works. Query parameter `known=1` (optional): the answer comes at once and runs no check: the last checked list with `cached:true` and `checkedAt` (ms), the key fields (`keySet`, `keyMasked`, …) read live, or `{harnesses:[],cached:false}` before the first check since the server started and after a sign-in change (until the next check): a sign-out, a finished sign-in, a run that fails on its sign-in for the first time, a working run or a saved key that clears such a failure, or a renewal of the login by the server that fails on a refused login or clears such a failure. A check that started before a newer one or before such a sign-in change never replaces the known answer. Without `known` every call runs the programs' own sign-in checks live (several seconds). The settings page shows the known answer only until the live answer arrives. |
| `PUT /api/harnesses/:name/key` | `{key}` | `{id,keySet:true,keyMasked}`: stores the program's own API key in the vault (a pasted `NAME="value"` line is accepted). `name` is claude (`ANTHROPIC_API_KEY`), codex (`OPENAI_API_KEY`, `CODEX_API_KEY`), antigravity (`GEMINI_API_KEY`; the app does not offer it, because the program ignores the key without a provider setting), or cursor (`CURSOR_API_KEY`); every run of that program gets only its own variables. The key is never returned in full, is hidden from `GET /api/secrets` and `GET /api/orbi/secrets` and cannot be used with `secrets/run`. `400` for another name, a malformed key or a token of a Claude account (`sk-ant-oat…`) |
| `DELETE /api/harnesses/:name/key` | | `{id,keySet:false}` |
| `POST /api/harnesses/:name/login` | | `{id}`: starts the program's login (Claude Code, Codex, Cursor, Antigravity) on the computer; with `COMPUTER=mac` Claude Code's is `claude setup-token` ([ADR 38](adr/0038-straight-on-the-mac.md)) |
| `DELETE /api/harnesses/:name/login` | | `{ok:true,revokeUrl?}`: cancels that program's running logins (Claude Code also signs out itself; with `COMPUTER=mac` its token is only deleted here and `revokeUrl` names the page where the user ends it at Anthropic) and removes its stored credentials from every Orbi of that program, the service account and the server's home; `400` for an unknown program |
| `POST /api/speech/install` | | `{id:"speech"}`: builds the speech input image (`orbitbot-speech`, needs Docker) in the background; poll `GET /api/logins/speech` (an install already running returns the same id) |
| `DELETE /api/speech/install` | | `{speech:false}`: removes the managed speech image and disables dictation. A separately configured transcription command is disabled until re-enabled from Settings. An active install or an image still in use must finish first. |
| `POST /api/harnesses/install` | | `{id:"install"}`: installs or updates all programs (Docker: rebuilds the Orbi image with the latest versions); refused with a sentence while the background setup of the server still builds the image; poll `GET /api/logins/install` |
| `GET /api/logins/:id` | | `{status:"running"\|"done"\|"failed",url,code,needsCode,error,tail,progress}`; a token that a sign-in prints is never in it. `error` of `install` with `COMPUTER=mac` is a finished sentence in the user's language |
| `POST /api/logins/:id/input` | `{text}` | Sends the code the browser showed (Claude Code) |
| `DELETE /api/logins/:id` | | Cancels |

A finished login copies the new credentials to every Orbi of that program and to the service
account. Claude Code keeps its login itself (ADR 37): nothing is copied, and a stored key or token of it is deleted. A run that fails with an expired or missing login shows a German hint instead of the
program's English error and marks the program until the next successful run or login.

## Plugins and MCP

| Method and path | Body / query | Response |
| --- | --- | --- |
| `GET /api/setup/composio?check=1` | `check` optional: ask Composio whether the stored key works | `{configured,valid?,error?,keyUrl,helpUrl,steps}`; `keyUrl` is where the user creates the key |
| `PUT /api/setup/composio` | `{key}` | Checks the key with Composio, then stores it as vault entry `composio`; `400` if Composio rejects it |
| `DELETE /api/setup/composio` | | Removes the key; the store returns to setup |
| `GET /api/plugins?q=&category=&connected=1&limit=&cursor=` | All optional; `q` searches Composio, `category` is one of the store categories (Nachrichten, Planung, Dateien, Wissen, Entwicklung, Design, Musik, Geschäft, Finanzen, Weitere; every plugin has one, what nothing places is "Weitere"), `connected=1` lists only connected plugins | `{plugins,composioConfigured,categories,nextCursor}` |
| `GET /api/plugins?all=1&known=1` | The whole store in one list: connected first, then the important apps, then by use, own MCP servers last (the app's Plugins page; search and category are done in the page). The server keeps the catalogue in `DATA_DIR/plugin-catalogue.json` (also across restarts). `known=1` answers from it at once without asking Composio (`known:false` when there is none yet); without it the accounts are read live and a catalogue older than 5 minutes is fetched again, every page of it. Storing or deleting the Composio key drops it | `{plugins,composioConfigured,known,categories,nextCursor:null}` |
| `?kind=app\|mcp` on `GET /api/plugins/{slug}`, `/actions`, `/status`, `/accounts` | An own MCP server may carry the name of an app: `kind` says which one is meant (`mcp` without such a server is 404). Without it the own server wins, as before | unchanged |
| `GET /api/plugins/suggestions` | | `{plugins}`: Gmail, Google Calendar, Notion, Slack, GitHub, Google Drive, Todoist (those Composio knows) |
| `GET /api/plugins/:slug` | | Store entry plus `accounts`; an own MCP server also has `url`, `command` and `args`. Through `botctl app` an Orbi gets only scheme, host and port of `url` and empty `args`, because a key may stand in them |
| `GET /api/plugins/:slug/tools` | | The tools from Composio or MCP. A Composio list of up to 20 tools comes as Composio sends it; a longer one is `[{slug,description,input}]` with a short description and all inputs in one line (`owner*: string (…); labels: array of string`, `*` marks a required one). A last entry `{note}` says that the list is cut off (after 10 pages) |
| `GET /api/plugins/:slug/actions` | | `{actions:[{id,label,description,readOnly,access:"allowed"\|"ask"}]}` |
| `POST /api/plugins/:slug/connect` | `{additional?}`, body optional | `{status:"connected"}` or `{status:"pending",url,accountId,expiresAt}` |
| `GET /api/plugins/:slug/status?accountId=` | `accountId` optional | `{connectionStatus:"connected"\|"pending"\|"failed"\|"none",…}`; with `accountId` always about the app's account, also when an own MCP server has its name; asked again for the same plugin (not with `additional`), the new connect card replaces the open one (`replaced`, hidden); a finished sign-in also updates the connect card (the server checks open cards every 15 seconds too, so no window has to ask) |
| `GET /api/plugins/:slug/accounts` | | `{accounts}` of this plugin |
| `POST /api/bots/:id/connect-link` | `{messageId}` of a connect card whose sign-in failed | The message with a new `url` and `accountId`, status `pending` again. 409 `connect_card_not_failed` otherwise |
| `DELETE /api/plugins/:slug/accounts` | `{accountIds?}`, body optional | `{ok,removed,failedIds}`; without ids all accounts of the plugin |
| `GET /api/plugins/accounts` | | `[{id,status,alias,wordId,statusReason,createdAt,toolkit}]`: all accounts of this installation's random user id, without tokens or connection state |
| `DELETE /api/plugins/accounts/:id` | | `{ok}` after ownership validation |
| `POST /api/mcp` | `{name,kind:"https",url,headers}` or `{name,kind:"command",command,args}` | `201 McpServer`; headers are `[{name,secret,field?}]` vault references |
| `GET /api/mcp` | | `[McpServer]` `{id,name,kind,url,command,args,headers,createdAt}` (header values are vault references). Through `botctl app` an Orbi gets only scheme, host and port of `url` and empty `args` |
| `DELETE /api/mcp/:id` | | `{ok}` |

The Orbi routes are `GET /api/orbi/plugins?q=`, `GET …/plugins/tools?plugin=`,
`POST …/plugins/connect` `{plugin}` and `POST …/plugins/run`
`{tool,arguments,connectedAccountId?}`. MCP tools use `mcp__server__tool`. Responses have
`status:"done"|"draft"|"denied"|"pending"`. Ordinary writes run without a card; ask-first
rules can tighten them. Money and deletion keep approvals; sends become drafts unless the
current request explicitly covers them. Composio credentials and MCP header values never
leave the daemon. Every connected plugin is available to every Orbi.

A store entry is `{slug,name,description,kind,category,logoUrl,connectionStatus,accounts,
noAuth,managedAuth,authGuideUrl,toolsCount}`; custom MCP servers add `custom:true` and `id`.
Accounts are `{id,status,alias,wordId,statusReason,createdAt}`; tokens never leave the daemon.

### Setup and store flow for the app

1. Setup step "Plugins": `GET /api/setup/composio`. If `configured` is false, show a key
   field and a link to `keyUrl` with the three `steps`. Send the key with
   `PUT /api/setup/composio`; show the `error` text on `400`.
2. Then show `GET /api/plugins/suggestions` as one-click tiles.
3. One click: `POST /api/plugins/:slug/connect` with `{}`. On `pending`, open `url` in the
   browser and poll `GET /api/plugins/:slug/status?accountId=…` every 3 seconds and on
   window focus, for up to 10 minutes. Stop at `connected` or `failed`.
4. Store: `GET /api/plugins` (tabs "Plugins"/"Verbunden" with `connected=1`, category pills,
   search with `q`, "Mehr laden" with `nextCursor`). Detail: `GET /api/plugins/:slug`,
   `…/actions`; "Weiteres Konto" sends `{additional:true}`; "Trennen" uses
   `DELETE …/accounts`.

## Vault and secure forms

| Method and path | Body | Response |
| --- | --- | --- |
| `GET /api/secrets` | | `[Secret]`: metadata only. `unreadable: true` on an entry the key of the vault does not open; the server runs on, using or saving an entry then answers `400`. Unreadable program keys are listed too, so they can be deleted |
| `POST /api/secrets` | `{name,kind,values:{field:text}}` | `201 Secret`; values are encrypted and never returned; a name another entry has answers `409 name_taken` (also for `PATCH`); a new `url` of a login that is no web address answers `400 vault_url_invalid`, a new `totp` that is no Base32 key `400 vault_totp_invalid` (values already saved are left as they are); names starting with `programm-schluessel-` are reserved for program API keys and answer `400` (also for `PATCH`, secure forms, `secrets/run`, `totp` and `browser-login`) |
| `PATCH /api/secrets/:id` | `{name,kind,values}` | `Secret`; non-empty fields replace old values, empty fields stay unchanged, a field set to `null` is removed (the Tresor page clears an optional address field this way) |
| `DELETE /api/secrets/:id` | | `{ok}` |
| `POST /api/secrets/:id/sites` | `{site}` | `Secret`; adds a website to a login's allowed sites ("Immer erlauben") |
| `GET /api/secrets/:id/form-values` | | `{id,kind,name,values}` for the app's forms (ADR 31): an `address` gives every field; a `payment_card` only `holder`, `expiry`, `last4` and `brand` (the card scheme from the first digits, such as `visa`, or `null`). Other kinds answer `400 secret_kind`, a missing entry `404 secret_not_found`. Never for Orbis (`botctl app`: Never) |
| `POST /api/secure-forms/:id` | `{values}` | Updated card with `status:"saved"` and `entryId`; no values enter chat history. A form from a purchase carries `shop`, `prefillId` (an address the app fills in from `form-values`) and `wake:{idemKey}`: after saving, the user's own first address becomes the default address (meta `vault.defaultAddress`; `-` while the only one belongs to a present), any other one is for this order alone, and the Orbi is woken with an `[event]` to order again with the same `idemKey` |

Kinds are `login` (`url,username,password,totp`), `api_key` (`value`),
`payment_card` (`number,holder,expiry` and an optional `cvc`, 3 or 4 digits, encrypted; `null` removes it; including saves from the [pay card](#cart-and-orders)),
`address` (`name,street,zip,city,country,phone,email`, all visible and readable by the Orbi, ADR 31 D4) and `note` (`value`). A **Secret** is only
`{id,name,kind,updatedAt}`. `ORBITBOT_VAULT_KEY` accepts 32 bytes as hex/base64; otherwise
`DATA_DIR/vault.key` is generated with mode 0600. Back up that key with the data directory.
A new key is made only while the vault has no entry; a key file is never overwritten, a damaged one next to an empty
vault is renamed to `vault.key.damaged-<id>`.

`GET /api/orbi/secrets` returns a string array of names
(without the server's own secrets: `composio`, every secret named in an MCP server header and
the program keys; `run`, `totp` and `browser-login` refuse these with `400`);
`POST /api/orbi/secrets/run` `{name,env,command:[argv]}` injects the value into that
subprocess on the Orbi's computer and masks output; `POST /api/orbi/secrets/totp` `{name}`
returns only the current six-digit code; `POST /api/orbi/secrets/browser-login`
`{name,url?,fields?}` signs in (an Orbi in `ask` gets a login approval card first, also on the saved site, without "Immer erlauben"; `auto` and `all` fill the saved site without one): it fills the user name and password, submits, goes through two-step pages and answers `{status,message}` (`done`, `needs_code`, `needs_user` for captcha or passkey, `no_form` when the page shows no login form, `failed`, or `form`); the `message` is German text for the Orbi. A missing entry creates a `secureForm` card for the user with `fields:["username","password"]` (`fields:["totp"]` adds `totp`) and the read-only `site` (`https://host` of `url`, shown before the user types); saving binds `site` as the entry's website. Any other host, also a sign-in host the website redirects to, is foreign and asks with a login approval card; nothing is remembered without the user's yes. An entry without a website asks the same card once for `url`'s site and keeps it after the user allows it. Exit code of `botctl browser login`: 0 only for `done`. A login card wakes the Orbi with an `[event]` once saved (api_key forms too).
The corresponding commands are `botctl secret list`, `secret run NAME --env VAR -- CMD`,
`secret totp NAME` and `browser login NAME [--url URL]` (a URL outside the saved website and the entry's `sites`, also one reached by a redirect, also of the saved address itself to a sign-on host, opens an approval card; "Immer erlauben" adds the site).

## Background setup

`GET /api/setup` reports the server's background installation after the Mac app's quick
install: `{state, step, total, text, share, error, harnesses, speech}`. `state` is `running`,
`ready` (Docker and the sandbox image with programs and desktop are there; speech input is
still building), `done` or `failed`. Without background work it answers `{state:"done"}`.
When a stage finishes, the server looks for the programs and the speech image again.
A setup that was killed starts again by itself, at most three times; then it is `failed` (`done` with an `error`
when only speech input was missing). After 90 seconds without news (`updatedAt`) the server looks whether the setup still
runs: with `unit: true` it asks systemd for the unit `orbitbot-setup`, else (an installation by hand) it looks
at the lock `/run/orbitbot-setup.lock`.

`POST /api/setup/retry` starts a `failed` setup again and answers like `GET /api/setup`; in every other
state it changes nothing. The server has no root rights: it writes `DATA_DIR/setup-retry`, which the
systemd unit `orbitbot-setup.path` watches. If the setup has not started after a minute, the state is
`failed` again. `409 setup_retry_unavailable` on a server that an older version installed.

## The user's Mac

`GET /api/mac` → `{"connected":bool,"paused"?:bool,"name"?:string,"since"?:rfc3339,"version"?:string}`. The Mac app keeps an
SSH reverse forward of its bridge to `<MAC_SOCKET_DIR>/<mac-id>.sock` (default
`/run/orbitbot/mac`, readable only by the service account, never mounted into a
container). Connected means a `*.sock` there, newest first, answers `GET /mac/info` within
3 seconds with any HTTP status (a sleeping Mac's socket still accepts, so accepting does not
count); `since` is that socket's mtime and `name` and `version` (of the Mac app) come from the answer, together with `uiPort`, the
local port of the tunnel, which is only used to refuse commands that go there
([ADR 35](adr/0035-orbitbot-is-the-users.md)). `paused` is true while the user has paused the access in the
app's menu: for the Orbis that Mac counts as away until it is switched on again. The web UI reads it in the
settings (the version of the Mac app). See [ADR 9](adr/0009-orbi-controls-the-mac.md).

## Brain

The Brain is the knowledge an Orbi searches, reads and writes ([ADR 28](adr/0028-brain-folder.md)).
`settings.brain` decides where it lives. With `null` it is the Orbi's memory (`MEMORY.md`) and the shared `USER.md`:
search and read work, writing is refused. With a path it is that folder on the user's Mac; every call goes through
the Mac bridge, and when the Mac is offline the answer is `503 brain_offline`, never memory. The Orbi routes are
`/api/orbi/brain/search|read|write` (see Orbi routes); their errors are in the code table at the top. With a
folder they are private: a relayed turn gets `403 relayed_private`, one card for searching and reading in the whole
delegation and one for every write.

`POST /api/brain/pick` (user route, no body) opens the Mac's folder dialog and answers `{"path":"<POSIX path>"}`, or
`{"path":null}` when the user cancels (any other failure is `502`). It saves nothing: the app then sends `PUT /api/settings {"brain":path}`.
`503 brain_offline` without a connected Mac. Only one dialog is open at a time: a second call while one is open is `409 brain_pick_open`.

The settings show the connected folder read-only (Einstellungen → Wissen → Second Brain → `Notizen ansehen`). Both
user routes run the same scripts on the Mac as the Orbi routes; the text is the user's own and is not masked. Without a
folder they answer `409 brain_memory_mode`, without a Mac `503 brain_offline`; the other errors are those of
`/api/orbi/brain/read`. Orbis never reach them through `botctl app`; they use `botctl brain`.

- `GET /api/brain/notes` answers `{"folder":"<path>","notes":["<relative .md path>",…],"more":bool}`: every note of the
  folder (`.obsidian`, `.git` and `.trash` skipped), sorted by byte order, at most 1000. `more` is `true` when there are
  more than that or the Mac bridge cut the list at 64 KB; the search finds the rest.
- `GET /api/brain/notes?q=<words>` answers `{"folder","hits":[{path,line,text}],"more":bool}`: the same plain-text
  search as `botctl brain search` (one line, at most 200 characters, else `400`). `more` is `true` when there were more
  hits than these (10 file names, 40 lines) or the Mac bridge cut the answer.
- `GET /api/brain/note?path=<relative .md path>` answers `{"path","text","cut":bool}`: the whole note, or for a note
  over 60 KB its first 60 KB up to the last whole line with `cut: true` (`404 brain_not_found`, `400 brain_bad_path`).

## Speech input

`POST /api/transcribe` accepts the raw audio body (up to 25 MiB) and returns
`{"text":"…"}`. `Content-Type` is used only to choose a temporary file extension.
The route returns 503 until `TRANSCRIBE_COMMAND` is configured or the `orbitbot-speech` image is built, 400 for an empty
body, and 502 for command failure or timeout. Transcription is local; the optional
Parakeet runtime and its VPS language check are documented in [Deploy](deploy.md).

## Approvals and rules

| Method and path | Body | Response |
| --- | --- | --- |
| `GET /api/approvals` | | Pending `[Approval]` of all Orbis; each says in `chatType` (`bot` or `group`) and `chatId` which chat shows its card (always the Orbi's own, also for work in a group). Through `botctl app` only the cards of the calling Orbi's own chat, and none in a relayed turn |
| `POST /api/approvals/:id` | `{decision:"allow"\|"deny"}`; a batch card (`kind:"batch"`) takes `{decision:"allow",items:[n],answers?:[{question:i,option\|options\|text\|confirm\|skip}]}` or `{decision:"deny"}` | Approval; `409` after a final decision; `400 batch_items_required` for a batch `allow` without `items`, `400 batch_item_unknown` for a number that is not on the card |
| `GET /api/mac-moves` | | `[{id,orbi,name,size,state,note}]`: moves of `botctl mac move` that are not finished; `orbi` is `null` once the Orbi is deleted. Through `botctl app` only the calling Orbi's own moves, and none in a relayed turn; `retry` and `cancel` of another's answer `404` |
| `POST /api/mac-moves/:id/retry` | | `{}`: try now; for a deleted Orbi this saves the file on the Mac |
| `POST /api/mac-moves/:id/cancel` | | `{name}`: stop; the file stays with the Orbi under this name (nothing is replaced). `409 orbi_gone` |
| `DELETE /api/mac-moves/:id` | | `{}`: delete the file of a deleted Orbi (`409 orbi_there` otherwise); only the user, never `botctl app` |
| `GET /api/approval-rules` | | `[ApprovalRule]` |
| `POST /api/approval-rules` | `{reason,mode:"allow"\|"ask",botId?,contains?}` | `201` ApprovalRule (an identical rule, same reason, mode, Orbi and `contains` with case ignored, is not added twice: the existing one comes back); `400 allow_rule_not_possible` for an `allow` rule with reason `geld`, `loeschen`, `nachricht`, `veroeffentlichen` or `system` |
| `DELETE /api/approval-rules/:id` | | `{ok}` |

Ordinary approval cards have `expiresAt:null`, including background requests. A late decision
reaches the Orbi as an `[event]` even after a server restart. A new direct request closes
ordinary approvals. A status question leaves them open. Legacy `order:` approvals and `grant:`
requests survive a new message and expire after 15 minutes. “Ask” wins over “allow”. “Allow” exists only for
`geheimnis`, `dauerhaft`, `kalender` (reading the calendar through Composio) and `privat` (reading contacts, messages, mail, calendar, reminders, notes, photos, browser history, passwords or login details with `botctl mac run` or `mac pull`; it asks by default unless the user's own request named that data): money (`geld`), permanent deletion (`loeschen`), sending in the
user's name (`nachricht`), publishing (`veroeffentlichen`) and account or security settings
(`system`) are always asked, ask rules stay possible for them, and an old allow rule for them is
deleted by a one-time migration and ignored at runtime. Approvals and approval cards carry
`sentence` (`{de,en}`: what happens, as a sentence read off the checked action, never the Orbi's words; batch items carry it too), `command` (the masked command, shown under "Details") and `alwaysAllow`, which tells the client whether to offer “Immer erlauben” (only where such a rule would spare the next card: never for `mac_ui:`, `app`, `batch`, `relay:`, an unreadable command (`:unklar`), login details that leave the computer or a load after private data was read). An allowed card covers later
actions for the same reason within a user request, except money, `mac_ui:` and `mac_escape:` actions
([ADR 16](adr/0016-one-approval-per-request.md)). Chat text never approves spending. Submitting
the [pay card](#cart-and-orders) approves one purchase and its amount. Eligible scheduled routines
can use a [purchase grant](#purchase-grants).

A batch card ([ADR 34](adr/0034-batch-approvals.md)) asks several actions at once. Its chat card is
`{kind:"batch",approvalId,status,origin,text,items:[{n,reason,label,text,detail,folder,account,why,rule,overwrite,status}],questions:[question card]}`;
item `status` is `pending`, `allowed`, `denied`, `used` or `ended`. Answers are written into
`questions` and go back to the Orbi with the decision, never as a user message. An allowed item
covers exactly its action, once, for 12 hours, until the user's next message, stop or "Chat
leeren". It never counts as "already allowed for this request". A denied item makes its reason ask
again for the rest of the request.

## Missions

The app's views of the Auftrag (step 6). These are user routes; an Orbi token gets `403`. The
Orbi's own routes are `/api/orbi/mission*` (below). The chat shows progress and results as
messages and delegations as expandable lines. The API retains `card`, `lanes` and `report`
in the snapshot. The app uses mission events for notifications and shows no separate live
or report card ([ADR 23](adr/0023-chat-as-messages.md)).

| Method and path | Query | Response |
| --- | --- | --- |
| `GET /api/missions` | `chat=bot:<id>\|group:<id>` (required), `limit=<1..200>` (default 20) | `[MissionView]` of that chat, newest first. `400 chat_invalid` for a missing or bad `chat` |
| `GET /api/missions/:id` | | One `MissionView`; `404 mission_not_found`. Through `botctl app` both mission routes only for the Orbi's own direct chat and the groups it is in, like their messages: another Orbi's chat is `403 app_forbidden`, a read needs a running turn and gets the relay card in a relayed turn |

- **MissionView**: `{id,chatKey,chatName,minimal,card,lanes,report,reportAt,createdAt,updatedAt,
  finishedAt,lastEventId,serverNow}`. `chatKey` is `bot:<id>` or `group:<id>`. `minimal` is a plain ask
  (no plan yet) with no report. `serverNow` is the server clock when the view was built.
  The server sends no timer events. `lastEventId` is the newest
  id of the mission log.
  - `card`: `{id,title,status,statusLabel,owner,elapsedSecs,doneWhen,steps,waitsForUser,open}`. `steps` are
    `{position,title,owner,status,proof?,sinceSecs?,note?}`; a proof is a short label (a file name, a host,
    "note"), never a raw value. `status` is `planning`, `running`, `waiting_user`, `waiting_mac`,
    `paused_limit`, `verifying`, `done`, `failed` or `cancelled`. Texts are in the Settings language.
  - `lanes`: one per handoff of the mission, oldest first: `{id,from,to,step?,state,stateLabel,elapsedSecs,
    task,result?}`. `state` is `queued`, `working`, `done` or `failed`. `task` is the step title (the mission
    title for a minimal mission), never the brief. `result` is the `Result` of the answer or its first two
    sentences, at most 240 characters; vault values are masked.
  - `report`: `null` until the report was saved, and always `null` for a minimal, cancelled or open mission.
    Else `{id,title,status,result,files,proofs,open,notChecked}`. `files` are file names, never paths. `proofs` lists only links, screenshots, checked commands and the user's confirmations (a file is in `files`; a note or a handover names no evidence).
    `reportAt` records when the server saved the report, once at the end of the owner's turn,
    including a failed turn.
  - No path, no `#id` and no tool name appears in a view.

A message while the Orbi works steers it at once ([ADR 23](adr/0023-chat-as-messages.md), addendum 2026-12-18): the
running turn is cut off, the message goes to the front of the queue and runs in the same session. Its prompt names the
orders that were cut off, so the Orbi answers first and then goes on. A routine, a job for another Orbi or a turn of another chat
that was cut off runs on afterwards. Check-ins, finish reminders and the first greeting are cut off and do not come back. The
same holds for a user's message in a group. While an Orbi is paused or held by a usage limit, a message still waits. The server writes no answers of its own: "Wie läuft's?" is a normal message and the Orbi answers it.

## Objects

- **Bot**: `{id,name,job,harness,model,effort,fast,figure,color,primary,version,
  unread,preview,lastMessageAt,working,waiting,paused,takeover,task,status?}`. `status` and `groupId` (the group it answers in, or null) exist while working. A turn that waits for a free run slot (`GET /api/run-limit`, another Orbi works) also shows `working:true` with the status "Wartet, bis ein anderer Orbi fertig ist"; a check-in nobody waits for shows nothing.
  `waiting:true` means a pause or a usage limit holds work that would run later:
  nothing works, but the stop button and a typed "Stopp" cancel it.
  `paused` is true while the Orbi is paused (pause menu or screen takeover); `takeover` is true
  only while the pause is a screen takeover by the user; `task` is the Orbi's `TaskNote` or
  `null` (there is no separate route for it). `unread` counts the Orbi's new chat messages since
  the user last called `POST /api/bots/:id/read` (each Orbi bubble or card that marks the chat adds one);
  the web UI shows it at the sidebar dot from 2 on and the total of all chats in the tab title.
  `lastMessageAt` is the time of the newest visible message or `null`; the handoff lines of a
  direct chat count (roles `peer`, `reply` and `sent`), and their `preview` names only the other Orbi
  ("Auftrag von Bea", "Antwort von Bea", "Nachricht gesendet an Bea"). Previews and work-log
  entries omit a routine's untrusted webhook payload.
- **Message** `{id,botId,role,text,card,error,fromBot,replyTo,reactions,attachments,cardAnswer,statusAsk,delegationId,requestId,msgKind,correctedAt,steps,heardAt,waitReason,at}`.
  A message of a check-in that nobody asked for carries `byItself: true` (absent otherwise).
  Direct replies carry `requestId` and `msgKind` (`interim` or `final`). Both are `null` on old rows,
  handoff lines and server texts. A card outside the say gate (question, approval, order, pay card)
  carries the `requestId` of its request and no `msgKind`; a status line has neither. Work the user stopped ends with a `status` row with `msgKind: "stopped"`, drawn as one quiet line. The asked Orbi's one `botctl say --here` sentence of a delegation
  is a `bot` row with `msgKind: "here"`, its `delegationId` and no `requestId`; clients draw it as a
  normal Orbi bubble. The last visible message of a turn that did work can carry
  `steps:{turn,count,ms}`. Details are available from `GET /api/turns/:turn/steps`. The server
  resends that message via `message` or `groupMessage` at the end of the turn. A second final
  answer of the same turn replaces the first quietly (same id); `correctedAt` stays `null` and the UI shows
  no mark. One of a later turn with other content is a new message.
  `requestId` of a user message names the order it cut off, if any. `heardAt`, `waitReason` and `statusAsk` are only set on
  rows from before 2026-12-18 (messages heard at a tool call, waiting messages, status questions the
  server answered); clients show nothing for them. `delegationId` links `sent`, `peer` and `reply` rows
  to their delegation (`null` for unmatched old rows), and the `--here` bubble to its delegation.
  The user API and `message` event also include `handoff` (`HandoffView`) on linked `sent`, `peer`
  and `reply` rows, never on the `--here` bubble. Roles include `user`,
  `bot`, `status` (old rows: the server's answer to a status question), `routine`, `peer` (asked by another Orbi), `reply` (the answer to this Orbi's question; a `done` row is written when the answer reaches the asker, also while it is still in the turn that asked, so the line stands before its summary; a later queued `[task done]` row of the same delegation is a second `reply` row that the web chat folds into the first), `sent` (a note of what this Orbi asked
  another Orbi via `botctl ask`; `fromBot` is the asked Orbi; stored as done and never run), `event`, `wake`, `checkin` and internal `group`
  turns. Frontends may hide wake/event messages.
- **Card** on a bot message:
  - `{kind:"question",question,options,descriptions?,recommended?,multi?,allowCustom,allowSkip,picked?,answer?,skipped?,confirmed?}`;
    `picked` is the chosen option index, or for `multi:true` cards an array of indices;
    `answer` is a typed answer, `confirmed:true` a “Ja” on a yes/no card (`options:[]`).
    Cards without `allowCustom` (made before it existed) allow a typed answer
  - `{kind:"handoff",question,options:["Erledigt","Gerade nicht"],picked?}`
  - A `payCard` shows the order and accepts payment for that amount. See [Cart and orders](#cart-and-orders).
  - `{kind:"approval",approvalId,reason,label,alwaysAllow,text,detail,status,origin,expiresAt,target?:[[label,value],…]}` (`target`: what the action hits, for a connected service its repository, file, id or recipient for a payment who gets it, how much with its currency and what for, and for a Mac command its folder when that is not the home folder; `label` is `owner`, `repo`, `file`, `folder`, `title`, `name`, `to`, `url`, `branch`, `table`, `channel`, `number`, `id`, `amount`, `purpose`, `more` (how many arguments are not shown) or the name of the argument itself. A list ends in `+N` when it goes on, a path with `..` says behind it where it leads, and login details are `•••`)
    When a command sends or publishes a file, `detail` holds a block per file between the command and the list of steps: `Inhalt aus Datei x:` with the content set in by two blanks (`(gekürzt: In der Mitte fehlen N Zeichen)` behind the name when it is cut), or `Inhalt aus Datei x, hier nicht gezeigt`. The chat shows the last two lines without a click.
    A card for a relayed request (ADR 16, D20) also has `relay:true` and `asker` (the Orbi that asked); `label` is "Bitte eines anderen Orbis", `reason` `system`, `alwaysAllow` false.
    A card that replaces something (a Mac file, `mac_overwrite:loeschen`, or an existing skill) also has `overwrite:true`: `reason` stays `loeschen`, the chat titles it "will etwas überschreiben".
  - `{kind:"error",fix,turn,harness?,delegated?,retried?}` on a failed run's plain error line (`error:true`); `harness` is the program of that run (in a group it can be another one than the Orbi's own), `delegated` marks a job of another Orbi, which cannot run again; `fix` is `login`, `key` (the API key was rejected), `model` or `retry` (empty for a failed job another Orbi asked for, which cannot run again; the app shows `retry` only on the newest error line and while the Orbi has nothing to do), `turn` the message whose turn failed (`POST /api/bots/:id/retry` takes the id of the error line itself), `retried:true` once it ran again. The raw harness text is not in the chat, only in the work log (`GET /api/bots/:id/log`)
  - `{continues:<message id>}` on an `event` message (hidden: the UI does not show event messages): the continuation queued after a provider usage limit (`hold_for_limit`) or a pause with a task note. A turn without an order to quote (a `[task done]`, an event, a first run) is queued again as it is instead. A routine's open run moves to the continuation and ends with it. `continues` is the id of the user or routine message whose order it carries on; a second limit hands the same id on, never the id of the first continuation. A background turn without an order of the user has no card
  - `{kind:"draft",channel,recipients,subject?,body,delivery?,attachments?,sender?:{accountId,toolkit,name,email},status,options,error?,errorCode?}` (`sender`: the mailbox a mail goes out from, set by the server only);
    `error` and `errorCode` say why the last send failed (the `code` of that answer); options are `Senden`, `Bearbeiten`, `Verwerfen`; only user draft routes execute them
- **Routine**: `{id,botId,name,cron,onceAt,instruction,enabled,catchUp,groupId,lastRunAt,
  createdAt,nextRunAt,report,reports,model,check,next,webhook,webhookKey?,trigger?,grant?,pendingGrant?}`. Orbi responses omit `webhookKey`. `trigger` is
  `{kind:"watch"}` for a price or availability watch, or the mail trigger; `grant` and `pendingGrant` (user routes
  only, each `null` when there is none) are the permission to buy that may pay now and the one that waits for
  "Erlauben", see [Purchase grants](#purchase-grants).
- **RoutineRun** `{id,routineId,messageId,trigger,status,at,note}`. Triggers include
  `schedule`, `once`, `catch-up`, `webhook`, `mail` and `manual`. `status` is `queued`, `done`, `quiet` (nothing new, no
  message), `error`, `stopped`, `skipped` (missed and not made up for, or every Orbi of its group was paused) or `busy`. `note` is one line for the user or `null`.
- **Group**: `{id,name,members,harness,model,effort,engine,createdAt,lastMessageAt,unread}`; `harness`, `model` and `effort` are what every member runs with in this group; `lastMessageAt` is `null` without messages; `unread` counts the messages from Orbis since the user last called `POST /api/groups/:id/read` (the user's own messages never count). A `group` event is sent when it changes.
  Also `instruction` (the group's standing instruction in every `[group]` prompt, or `null`; vault values masked; it never waives an approval), `lead` (the member that coordinates the running discussion, or `null`) and `waiting` (ids of members whose turn for this group is queued and has not started). A `group` event also follows when a group turn is queued or ends.
- **GroupMessage** `{id,groupId,sender,routine,text,replyTo,reactions,attachments,kind,msgKind,requestId,delegationId,steps,at}`.
  Discussion messages have `kind:null`. A `null` sender identifies the user or the routine
  named in `routine`. `status_ask` and `status_answer` mark old server-handled questions and replies (none are written since 2026-12-18).
  A `handoff` row names the asker in `sender` and carries `delegationId` and the `handoff` view
  in both history and `groupMessage` events. `requestId` refers to the user's root message
  and is `null` on old rows, introductions and routine discussions. Any speaker's reply can
  carry `msgKind:"interim"` or `"final"`. Older histories can contain `kind:"route"` lines
  with `msgKind:"member"` contributions. These legacy rows and handoffs do not count as unread.
- **Approval**: `{id,botId,messageId,reason,kind,text,detail,status,alwaysAllow,origin,
  expiresAt,createdAt,decidedAt}`. Status is `pending`, `allowed`, `denied`, `expired` or
  `closed`.
- **HandoffView** (ADR 23): `{id,rootId,fromBot,toBot,say,brief,reply,state,reason,createdAt,finishedAt,notes,noteLabel,files,approval}`, read from the
  delegation, never stored. `say` is the asker's one sentence (`botctl ask --say`), empty without one (the brief is never shown as a bubble)
  `brief` and `reply` are cleaned: no answer-format frame and no list of copied files. `state`
  is `asked` (queued), `working` (running), `replied` (answered with text; `reply` holds it), `quiet` (answered without text),
  `failed`, `stopped` (cancelled) or `expired`; the last four carry a `reason`, the open states and `replied` do not.
  `files` lists what the asked Orbi showed in its own chat during the job, `{id,name,mediaType,size}`: the files of its messages after
  the job's turn until the job ended (an open job counts every later one), from at most 50 messages, however old the job is and
  however much the Orbi wrote since; the pair page draws a diff or a table as a card (D17). `notes` lists the corrections a reworded ask joined to the running job, oldest first: `{text,at,delivered}` (`text` cleaned,
  `delivered` once the working Orbi has heard it); `noteLabel` is "Korrektur an X weitergegeben" when there are notes, else
  `null`. A note changes nothing else: the state, the answer and "exactly one answer" of [ADR 14](adr/0014-durable-delegations.md)
  stay, and the `sent` and `peer` rows go out again over the `message` event when a note is added or delivered.
  `approval` is the id of an approval card the asked Orbi opened during this open job (it waits in its own chat), else `null`;
  the line then says "wartet auf deine Freigabe" and links that chat. The rows go out again when such a card opens or closes.
- **ApprovalRule**: `{id,reason,mode,botId,contains,createdAt}`.
- **Delegation**: `{id,fromBot,toBot,origin,parentId,rootId,depth,brief,status,reply,deliveredAt,
  turnId,messageId,replyMessageId,createdAt,deadline,attempts,finishedAt,say}`. `say` is the sentence of `botctl ask --say` (masked, at most 200 characters) or `null`. Status is `queued`,
  `running`, `answered`, `failed`, `cancelled` or `expired`; it ends exactly once and
  `deliveredAt` is set exactly once, when the asker read the answer or got its `[task done]`
  turn (a silent answer is delivered without a turn). `origin` is the group the asker was
  answering in (`null` = its direct chat); a late answer is answered there.

## SSE events (`GET /api/events`)

Each event's `data` is one JSON object with a `type`. Every event except `resync` has an
`id:` line, a number that grows. A client that reconnects sends it back as `Last-Event-ID`
(the browser's `EventSource` does this by itself) and gets exactly the events it missed from the
server's last 500; the first event is `resync` when some of them are gone (a restart, or more than
500 events), and then the client reloads its state. A first connection replays nothing.

A quiet stream gets a named event `ping` (`event: ping`, `data: {}`, no `id:`) every 15 seconds
instead of a comment line. `onmessage` does not see it; the web UI listens for it and opens a new
stream when nothing, not even a `ping`, came for 45 seconds (a tunnel or proxy left the old one
half-open after a server restart).

| Type | Fields | Meaning |
| --- | --- | --- |
| `bot` / `botDeleted` | `bot` / `botId` | Orbi changed or was deleted |
| `message` | `message,bot` | New or updated direct message/card. The `sent` and `peer` rows of a delegation come again, with the new `handoff`, at every state change (asked, working, answered, ended, handed on): same `id`, no new event type |
| `status` | `botId,working,status?,groupId?,turn?` | Run started, changed or finished. `status` is one short sentence for the live line, never a tool name, command or JSON: a fixed German sentence ("Ich lese deine E-Mails", translated by the client) the Orbi's own from `botctl task now`, or a short topic read from its announcement or search words. Sent only when the line changes, at most every 4 s apart from waiting states ([ADR 44](adr/0044-the-live-line-says-what-it-is-about.md)); `turn` is the key of the run's steps (`GET /api/turns/:turn/steps`; no client opens them yet). While the next turn waits for a free run slot the event says `working:true` with "Wartet, bis ein anderer Orbi fertig ist", and `working:false` when the slot is free, right before the turn's own start |
| `approval` | `approval` | Approval opened or decided |
| `group` / `groupDeleted` | `group` / `groupId` | Group changed or was deleted |
| `groupMessage` | `message` | New or updated group message. A corrected final and a `handoff` whose state changes keep their original `id`. |
| `routinesChanged` | `botId` | Refresh this Orbi's routines, including when a missed run was skipped or a recurring run found its group busy. |
| `mission` | `mission,changed` | A mission was created or written: `mission` is the full `MissionView` (see Missions), so getting one twice does no harm. `changed` is `{from,to}` only when this write moved the status, else `null`. The web chat draws no card from it (ADR 23); the Mac app turns it into a notification |
| `resync` | | Events were missed; reload state |

## Orbi routes (`botctl`)

All routes below are under `/api/orbi` and use the run token. The caller is that
token's Orbi.

| Route | `botctl` command |
| --- | --- |
| `GET /bots` | `botctl bots` (includes versions) |
| `GET /app-guide?topic=` | `botctl app guide [TOPIC]`: plain text, what the Orbi may do with each user route, then this file's user-API sections (with a topic only those that name it) |
| `ANY /app/{*path}` | `botctl app METHOD PATH [JSON]`: the user route `/api/PATH` as the user would call it, with its answer. The class in `app_bridge.rs` decides first: free; always after an approval card that shows the whole body (a body over 4000 characters is `400` with code `app_body_too_long`; the same call goes through once within an hour after the user allowed its card, however long the card was open; `202 {status:"pending",message}` until decided, `403 {status:"denied",message}`); or never, `403` with code `app_forbidden` and the reason. An unknown route, or a path with `%`, `.`, `..` or an empty part, is `404` with code `app_route_unknown`; a `/bots/:id` path naming no Orbi is `404`. A body that sets `primary` on `/bots`, or names `approvalMode` on `/bots` or `/settings`, is never bridged. Every call is written to the Orbi's log. Hardening (2026-12-08): reading the own direct chat or a group chat is a relayed-turn card like `botctl history` (D20), and a group only for its members (`403 app_forbidden` otherwise); without a running turn of the Orbi these reads are `403 no_running_turn`; `PATCH /groups/:id` of a group the Orbi is not in is a card; `preview`, `task` and `status` of other Orbis (of every Orbi in a relayed turn) are emptied and `webhookKey` is never returned; `POST /skills` with an existing name is a card ("Bestehenden Skill überschreiben"; the name is trimmed and cut to 40 characters like the save does); `POST /mcp` with `headers` (vault values) or `kind:"command"` (a program on the server itself, outside every container) is never bridged; `POST /brain/pick` (the folder picker on the Mac) and the user's Brain view (`GET /brain/notes`, `GET /brain/note`) are never bridged; creating, changing, running or deleting another Orbi's routines (`POST /bots/:id/routines`, `PATCH/DELETE /routines/:id`, `POST /routines/:id/run`) is never bridged; `PATCH /bots/:id` is free for the Orbi itself and for other Orbis, like `botctl orbi update` (2026-12-16: cards only for money, sending, deleting for good and publishing; since 2026-12-22 a relayed turn needs the relay card); a card used up by a call at the same time makes this call `409` with code `card_used`. A card's use is stored in the database (`app-used`), so it survives a restart. Since 2026-12-16 (review): `GET /pairs/:a/:b` only for one of the two Orbis, with the relay card in a relayed turn; `GET /delegations` only the Orbi's own; `GET /missions` and `GET /missions/:id` only for the Orbi's own direct chat and its groups; `GET /harnesses/auth` without `account`, `keyMasked` and `verifyUrl`. ([ADR 24](adr/0024-orbis-use-the-app.md)) |
| `POST /bots`, `PATCH/DELETE /bots/:id` | `botctl orbi add\|update\|remove`; every Orbi; never itself or the primary's deletion; stale versions fail. In a relayed turn a new Orbi and a new name, job or program are `403 relayed_private` with one card for the user, here and through `/app/bots`; the same goes for a new group and a new name, members or instruction of a group (`/app/groups`) |
| `GET,POST /routines`, `PATCH,DELETE /routines/:id`, `GET …/runs` | `botctl routine list\|add\|update\|remove\|runs` (own routines only). `GET /routines?all=true` (`routine list --all`) answers `{text}`: one line per routine of every Orbi with its name and next run, without instructions or webhook keys; one-time routines that have run are left out. In a relayed turn adding a routine, changing its name, instruction or start and switching it on is `403 relayed_private` with one card for the user; pausing and deleting are free |
| `GET /skills`, `GET /skills/:name` | `botctl skills`, `botctl skill <name>` |
| `GET /mission` | `botctl plan`: `{mission: MissionWithSteps\|null, text}` for the open mission of the turn's chat (`text` is German, for the Orbi) |
| `POST /mission/plan` `{goal,doneWhen?,title?,steps:[string],revise?,new?}` | `botctl plan "<goal>" --done-when … --step "<title>[ @Orbi][ #kind]" [--title] [--revise "<reason>" \| --new]`: creates the plan, or revises it with `revise`; a second plan without `revise` or `new` is `409 plan_exists`. An empty `goal` or `doneWhen` keeps the old value when revising. `{mission, text}` |
| `POST /mission/steps` `{step}` | `botctl step add "<title>[ @Orbi][ #kind]"`. `{mission, step, text}` |
| `POST /mission/steps/:position` `{action:"start"\|"done"\|"fail"\|"skip", proof?:{kind,value}, reason?}` | `botctl step start\|done\|fail\|skip N`; `proof` only with `done` (kinds `file url text command screenshot`; the server alone sets `delegation` and `user_confirmed`), `reason` is required for `fail` and `skip`. `botctl step done --file|--screenshot` checks the local path first (it exists, is a file, is not empty) and sends nothing otherwise. `{mission, step, text}` |
| `POST /mission/finish` `{outcome?:"done"\|"failed"\|"cancelled", reason?}` | `botctl finish [--failed "<reason>" \| --cancel "<reason>"]`; `done` only passes when every step has its proof, else `409 mission_open` lists what is missing. `{mission, text}` |
| `GET /history?before=&limit=&q=&chat=&orbi=` | `botctl history [--search TEXT] [--before ID] [--limit N] [--chat direct\|GROUP] [--orbi NAME]`; default is the chat of the turn, `404` for a group the Orbi is not in. `orbi` (name or id) reads that Orbi's direct chat (one user, [ADR 24](adr/0024-orbis-use-the-app.md)); the gates of `find` below apply, an unknown name is `404`. In a group turn `task/note` stays empty. With `q` it is a search: `[{id,role,text,at}]`, the newest first, 8 hits (`limit` up to 30) and 6,000 characters at most. It covers messages, cards in words (order, names, prices) and, in the own chat of the turn, the notes of earlier summaries (`Notiz n…`) and the memory files; typing slips and other forms of a word count. Without `q` a page of messages, a card in words under its text |
| `POST /history/forget {ids:["12","n3"]}` | `botctl history forget ID [nID…]`: takes messages and notes (`n…`) of the chat of the turn out of every search of an Orbi, and in a direct chat the message that asked for it. `{forgotten}`; `400 ids_invalid`. The user still sees them |
| `GET /find?q=&limit=1..30` | `botctl find "<words>" [--limit N]`: searches orders (with their pictures), result cards and messages of all direct chats and groups, the names of files sent in them and the work logs of every Orbi. `{hits:[{kind,orbi,group,at,text,pictures:[attachment id],links:[picture URL],message}]}`, best first: orders weigh more than messages, then with a picture, then newest; default 8. Short and filler words only count when there is nothing else. The running turn of the caller is left out; what "Chat leeren" removed is not found, orders stay. Vault values are masked; memory files and the vault are not searched. An empty `q` is `400 query_invalid`. **Gates** (also `find/copy` and `history?orbi=`): a check-in is refused (`nudge_only_reads`); a run that mail, a webhook or a check script started, a routine such a run made or changed (also over the app bridge, until the user writes a new instruction) and every turn that goes on from one is refused in every approval mode (`403 outside_run`); a relayed turn needs the user's card. **Outside runs:** the mark is stored on the turn when it starts and goes on to everything it causes (approval answers and expiry, question and connect cards, jobs for other Orbis, group rounds, routines, order events, continuations after a limit or restart), also after its routine is deleted. Such a run also reads no other group or pair (`history --chat`, `/groups/{id}/messages`, `/pairs/…`, group missions; only the group of the run itself), and new skills, Orbi and group changes, and the asked Orbi's own chat need a card in every approval mode |
| `POST /find/copy` `{attachment}` | `botctl find show ID ["sentence"]`: copies another Orbi's file into the caller's files and returns the Attachment (then `say` shows it). Same gates as `find`; a folder or an unknown id is refused |
| `GET /log?limit=` | `botctl log [--limit N]` |
| `POST /ask` `{to,text,new?,step?,say?,wait?}` | `botctl ask`; `Delegation` plus `message` (the text botctl prints). Waits up to `ASK_WAIT_SECS` (default 90, at most 110) only while the other Orbi is free; `wait: false` (`botctl ask --no-wait`) never waits, so an Orbi can ask several Orbis at the same time; a busy Orbi, a loop in the chain or a longer job returns the open delegation at once and the answer comes later as one `[task done]` turn. The same call in the same turn returns the same delegation. Without `new: true`, an ask while the same Orbi still works on an open delegation of the caller's task joins that one at once without waiting (`joined: true`, the message names it; the answer still arrives only once); `botctl ask --new` sets `new` for a genuinely different job. `say` is one sentence for the user's handoff line (cut to 200 characters, secrets masked); it is no part of the idempotency key, and a joined ask keeps the sentence of the first. `409 delegation_limit` past the chain limits `step` (a number from 1) ties the delegation to that step of the chat's open mission and appends the answer format to the text; without it the server picks the one fitting step of a plan mission, or links a plain ask quietly to step 1 of a minimal mission (no answer format, same text and join as before; step 6 phase 2) |
| `GET /delegations`, `GET /delegations/:id` | `botctl delegations`, `botctl ask --status N`; only the caller's own delegations; reading a finished answer as the asker counts as its delivery |
| `POST /say` `{text, attachments?, final?, show?, here?}` | `botctl say [--final] [--show] [--here]` posts a direct or group reply. With files, `text` may be empty. A `text` that is only a command switch (`--help`, `-h`, `--final`: two dashes and a lowercase word, or one dash and one letter) answers `400`, also with files, ("Nicht gesendet: Der Text ist nur ein Schalter von botctl …"); `botctl` itself shows its help for `--help` or `-h` after any command and before a `--`, and sends nothing. Words after `--` (`botctl secret run db --env PGPASSWORD -- psql -h host`) and the words of `browser`, `mac`, `screen type` and `screen key` are passed on or typed as they are. `here: true` is one sentence alone: with `attachments` or `final: true` it answers `400` ("Nicht gesendet: … ohne `--file` und ohne `--final`"), and `botctl` refuses it before uploading. In a delegation turn (`[agent]`) it posts the text (at most 300 characters, else `400` "Zu lang") as a bubble in the asked Orbi's own chat instead of adding it to the answer, outside the say gate: its one sentence about what it was asked, masked, marked `msgKind: "here"` and linked by `delegationId`, the chat unread. It is posted once per delegation, not per turn: a second `here` of the same delegation (also from the follow-up turn of a correction or a turn resumed after a restart) posts nothing and answers `200 {ok, sent: false, reason: "here_once", message}`. The bubble never counts for an approval: it is skipped when the user's words are checked against the Orbi's reply right before them ([ADR 16](adr/0016-one-approval-per-request.md)). Outside a delegation turn `here` is a plain `say`, without the length limit. See [Reply limits and files](#reply-limits-and-files) and [Group discussions](#groups-and-shared-skills). |
| `POST /show` `{card, text, afterText?, replace?}` or `{cards: [...], text, afterText?, replace?}` | `botctl show FILE.json [FILE.json…] --text T [--text-after A] [--replace]` (a file holds one card or a JSON array of cards; one card is sent as `card`); block cards in the chat (step 7, ADR 29). `card` is `{type, …fields}` with `type` one of `products`, `parcel`, `flights`, `hotels`, `places`, `map`, `weather`, `table`, `grid`, `calendar`, or `line` (a short status line `{icon, title, text}`; `text` is then optional). `cart` and `order` are built by the server only (`403 card_kind_reserved`); `order` carries the German `status` text and the order's state name `state`, which the client shows in the UI language (an older card without `state` keeps its text); every other type takes data from any source (ADR 31 D6). `parcel` is a parcel not tied to an OrbitBot order: `{carrier, number, status}` required, `shop`, `items`, `eta`, `carrierColor`, `progress` (0 to 1), `problem`, `url` (the carrier's tracking page) optional. `image` is optional in `products`, `hotels` and `places` (the client draws a quiet placeholder), and `open` is optional in `places` (no open/closed label then). `places` takes an optional `source` (up to 60 characters, "Google Maps", "OpenStreetMap"): the card's foot names it; without it the foot shows only the map button, or nothing. The `weather` card's temperatures are always °C; the client's °F/°C switch only changes what it draws, for every weather card of the chat at once (the last choice is kept in the browser), it shows five days and the rest behind "Mehr anzeigen", and its foot names `source` and `at`. `calendar` holds every appointment of an answer in one card: `{title?, free?, items: [{date, until?, from?, to?, title, where?, color?}]}` with 1 to 200 items; `date` and `until` (the last day) are real ISO dates, `from` and `to` a time of day (stored as `HH:MM`; an all-day appointment has no `from`), and a card without dates or with the old `day` is refused with the way to write it. The client sorts them and draws one day as a list, up to three weeks as a page each and more as a page per month, opened at the next appointment; several `calendar` cards of one message are drawn as one. A `products` entry whose page has something to choose (color, size, storage …) also carries `options` `[{name, values}]` (up to 4 options of 40 values), `variants` `[{pick, price?, was?, stock?, image?, url?}]` (up to 120; `pick` holds one index into `values` per option), `shown` (the choice the entry's price stands for, -1 none), `chosen` (the preselection) and `exact` (every combination is listed). The server reads them from the shop's page only and drops any the Orbi wrote; the Orbi may write `variant` (text) to say what to preselect. `products`, `hotels` and `places` hold 1 to 200 entries; the client draws them as a wrapping grid, the first 6 and an "Alle N zeigen" button from 7 on, which adds the next 48 to the shown entries ("Weitere M zeigen · noch R" for the rest). The server stores `{kind: "block", v: 1, type, rev, …}` (a line: `{kind: "line", icon, title, text}`) on the message; the client draws it with `core/blocks.js` and shows "Karte nicht darstellbar" for an unknown `v` or `type`. Checks (`crates/server/src/cards`): at most 128 KB per card, depth 6, 200 entries per list (smaller caps per type elsewhere), strings up to 500 characters, finite numbers in range, fixed word lists, colours `#rrggbb`, links `https:` only, pictures only `attachment:<id>` of a file of the calling Orbi (shown from `/api/attachments/<id>`) or `/api/tiles/…`, no unknown fields; an error is `400 card_invalid` (German text naming the field) or `400 card_image_not_attachment`. `text` (1 to 2000 characters, a longer one is refused with `400 card_invalid` and never cut; required except for a `line`) goes through the say gate of [ADR 23](adr/0023-chat-as-messages.md) as a `--final` text, so it can answer `200 {ok, held, reason, message}` or the refusal codes of `POST /say`; when it posts, the card is set on that bubble and the answer is `200 {ok, shown: true, messageId}`. `afterText` (`--text-after`, trimmed, at most 2000 characters, longer is refused as well) is a text under the last card of this show; a card of the list can carry its own `afterText` field instead. Both must be a string or `null`, else `400 card_invalid` (the card field is taken off before the type check, so it is the one extra field a card may have, and the body's `afterText` wins for the last card). The server stores it on that block card as `afterText`; with `replace` a card without the field keeps the text of the card it replaces, and an empty one (`""`, blank or `null`, `--text-after ""`) removes it. An empty text is never stored. The text under a card does not go through the say gate (like every further show of a request, see below): the gate checks only `text`. The client draws the cards up to and including a card with `afterText`, then the text as a bot bubble of its own (markdown, no hover bar), then the next cards; each card keeps its `data-card` index. A `line` takes no text under it (`--text-after` or its own `afterText` field: dropped, said in `message`; a dropped `--text` too, one sentence naming both), and in a group the text under the card is not posted. An answer has any number of cards. `cards` takes one or more, together at most 2 MB (else `400 card_invalid`), all checked before any is shown (an error names the card: "Karte 2 von 3"; a `line` cannot be in the list). Every further show of the same request adds its cards to the request's final bubble, in order and without the say gate, as long as the user has not written since and the bubble holds no card of another kind; its `text` (then optional) joins the bubble's text as a new paragraph. With `replace: true` each card takes the place of the last card of the same `type` in that bubble (appended when there is none, its `rev` raised) and `text` replaces the bubble's text (marked corrected). Storage: one card stays `{kind: "block", …}`; two or more are `{kind: "stack", v: 1, rev, cards: [block, …]}` in the same `card` field, so old messages read unchanged; the stack's `rev` rises with every change, each card keeps its own `rev`. A bubble holds at most 20 cards and 512 KB; a card past that starts a new bubble, in a group too (`messageIds` lists them all). The answer is `200 {ok, shown, messageId, cards}`. The client draws a stack one card under the other (`.blk-stack`); card `i > 0` has `data-card="i"` and keeps its own view. In a group the cards go on the Orbi’s bubble of this turn (`GroupMessage.card`, same shapes); a further show of the turn joins it. A `line` and a `products` card are not shown there (the cart belongs to one Orbi’s own chat; `200 {ok, shown: false, message}`). "Buchen" and "Tisch reservieren" show a summary and send the user's request from there; "Tisch anfragen", "Verfolgen" without a `url` and "Kaufen" send theirs at once (ADR 31), the server's pay card is the money approval. The "Verfolgen" link of a `parcel` with `url` opens the carrier's page in a new tab. A card changes later through `App::update_card` (`rev` + 1, pushed as a normal `message` event); the client keeps the higher `rev`, so a `show` that changes a bubble gets a `rev` above the old card's. Required lists (`items`, `legs`, `rows`, `columns`) may not be empty (`card_invalid`, "ist leer"). A `line` is a message of its own outside the say gate and does not count as the run's answer: the closing text of the turn is still posted; it is not shown in a group or `[agent]` turn (`shown: false`), and a `--text` sent with it is dropped (said in `message`). `botctl show` uploads every `file:PATH` string of the card (`"image":"file:bild.jpg"`) with `POST /attachments` and sends `attachment:<id>`, so the picture gets no chat bubble of its own. Before the check the server also turns web pictures into attachments of the calling Orbi (`card_images.rs`): every `image` that is an `https://` (or `http://`) link is downloaded, and an entry of `products` without `image` but with an https `url` gets that page's preview picture (`og:image`, `twitter:image`, `image_src`); `hotels` and `places` get photos of their page (see [place and map](#places-weather-and-map)). The fetch is the price watch's (https only, public addresses only, pinned, redirects checked again; 6 MB per picture, the first 1 MB of a page, 8 s per picture, at most 24 at a time and 40 per show; a `hotels` or `places` card: up to five for each of the first 12 entries, one for each up to the 40th); only PNG, JPEG, GIF, WebP and AVIF by their first bytes count. A picture that cannot be fetched is removed and the card is still shown, so a stored card never holds a web address. `price` is optional in `hotels` (the client then shows no "/Nacht"). `POST /api/orbi/cart` does the same for its one item. |
| `POST /check-images` `{sha1, source}` | `botctl screen shot`, the Mac screen shot and images of `botctl mac ui`, and `botctl browser screenshot <file>` report the SHA-1 (40 hex digits) of a picture the Orbi took to check its own work; `source` is `screen`, `mac_screen` or `browser`. Every upload (`POST /attachments`, the chat's own uploads, files fetched for a path chip) stores its SHA-1; an old attachment gets it the first time it is checked. A file named by a path chip (`[x](datei:/pfad)`) that is a check image is not attached on its own. |
| `POST /attachments?name=` (raw body, at most 25 MB) | `botctl say --file`: the Orbi uploads a file from its sandbox; returns the attachment (`id`, `name`, `mediaType`) |
| `POST /question` `{title\|question,options?,recommended?,selectionMode?\|multi?,allowCustom?,allowSkip?}` or `{questions:[…]}` | `botctl question`; 2–9 options or none (yes/no); `questions` (1–10) stores one card per question, shown as one card to click through; options may be `{label,description?}` objects and `multiSelect` is accepted for `multi`; the answers arrive together in one user message |
| `POST /handoff` `{text}` | `botctl handoff`; exit 0 = done, 1 = declined/pending |
| `POST /approve` `{reason,text,said?}` | `botctl approve`; exit 0 only when allowed (by the user's words, the approval mode or the card) |
| `POST /approve/batch` `{items:[{mac\|shell\|push\|plugin\|send\|approve, cwd?, why?, arguments?, account?}], questions?}` | `botctl approve --all`; 1 to 10 items (`send` is a `/send` body, `approve` is `{reason,text}`), up to 10 questions. The server judges each item like the route that will run it; free ones are named and left off. `{status: none\|allowed\|partly\|denied\|pending, message}`, exit 0 only for `none` and `allowed`. `400 batch_count`, `batch_money`, `batch_alone` (screen, login, unreadable command, mail reply, login details, a file the card cannot show, a shell item of Codex, Cursor or Antigravity, a plugin call whose target cannot be named, no account that could run it), `batch_not_exact`, `batch_hidden`, `batch_too_long`, `batch_duplicate`, `batch_why` (a deletion without a reason), `403 batch_relayed` for a turn that works for another Orbi, `403 own_app` for an item that reaches OrbitBot itself (ADR 35) |
| `POST /draft` `{channel,recipients,subject?,body,delivery?,account?,attachments?:[id]}` | `botctl draft --channel C --to R [--subject S] [--tool T] [--account ID] [--file PATH…] "…"` (each `--file` is uploaded first; ids must be this Orbi's attachments) |
| `POST /send` same fields | `botctl send …`; direct after the user's explicit current request or when the approval mode allows it, otherwise a draft |
| `POST /brain/search` `{query}` | `botctl brain search "<words>"`; `{source:"memory"\|"brain",hits:[{path,line,text}],more:bool}`, case-insensitive plain-text match (an accented letter matches however a file spells it), at most 50 hits (at most 10 file-name hits, the rest lines; `more` is `true` when there were more), `text` at most 300 characters around the first match (the start of the line, or "…" and the text from shortly before a match further in; a line of more than 1200 bytes in a folder shows its start), the whole line masked before it is cut; only the file name itself (not the folders above it) is matched; a file name that matches has `line:null,text:""`. Without a Brain folder it searches the Orbi's `MEMORY.md` and the shared `USER.md`, with a folder only that folder on the Mac (`.obsidian`, `.git`, `.trash`, the backups of `replace` in `Orbit-Sicherungen` and non-`.md` files are skipped). Every text is masked like other Orbi output |
| `POST /brain/read` `{path,heading?}` | `botctl brain read <path> [--heading "<heading>"]`; `{source,path,text}`. In a folder one read is at most 64 KB (the Mac bridge cuts its output there; the server allows 60 KB of note): a larger note answers `413 brain_too_large` and must be read by `heading`. `heading` returns only that section (up to the next heading of the same or a higher level, code fences ignored, case-insensitive), cut on the Mac so only the section crosses; `404 brain_heading_not_found` if missing. Memory files read up to 200 KB. Without a folder only `MEMORY.md` and `USER.md` can be read (`404 brain_not_found`) |
| `POST /brain/write` `{path,mode:"create"\|"append"\|"replace",text}` | `botctl brain write <path> --mode … [--text "…"]` (without `--text` from stdin); `{source:"brain",path,mode,backup}`, `text` at most 100 KB. Without a folder it writes nothing: `409 brain_memory_mode`. With a folder: `create` makes parent folders and fails with `409 brain_exists`; `append` needs an existing file; `replace` first copies the old file to `06 Archiv/Orbit-Sicherungen/<path with / as __, last 100 bytes>-<hash>-<YYYYMMDD-HHMMSS>.md`, writes a temporary file next to the note and moves it over the note (never half written), and returns the backup path in `backup` (else `null`); with more `••••••` in `text` than the note holds it changes nothing (`409 brain_hidden_values`). No approval card, see [ADR 28](adr/0028-brain-folder.md) |
| `POST /mac/run` `{command,cwd?,timeout?,why?}` (seconds, 1–600, default 60) | `botctl mac run CMD [--cwd DIR] [--timeout S]`; answer `{exitCode,stdout,stderr,stdoutTruncated,stderrTruncated,timedOut}`; `409 brain_use_botctl` when the command writes a note into the Brain folder. Script files the command starts are read from the Mac (up to 40 KB) and judged like the command; a shell or AppleScript file that runs first is put into the command, so what runs is what was judged. A script that cannot be read asks in every mode. Commands in `do shell script`, commands code hands to a shell and scripts started by scripts are judged too (4 deep, 16 texts; beyond that the script counts as unread). Files the command replaces are copied to `~/Library/Application Support/OrbitBot/Sicherungen` first (up to 100 MB each, not temporary folders or the Orbis' own work folders; in Downloads a failed copy asks nothing). Where that is not possible the card says so and stays one in "Auto", and after a yes the command runs without the copy; a copy that fails only right before the run asks with such a card instead |
| `POST /mac/pull` `{path}` | `botctl mac pull MAC_PATH [SANDBOX_PATH]`; the file as a stream (`application/octet-stream`, up to 200 MB) |
| `POST /mac/push?path=&overwrite=0\|1&why=` raw bytes (`Content-Length` required) | `botctl mac push SANDBOX_PATH MAC_PATH [--overwrite]`; answer `{path,bytes}`, 409 if the file exists without `overwrite=1`, `409 brain_use_botctl` when `path` is a note (`.md`) in the Brain folder; with `overwrite=1` and an existing file it asks first (below) and answers `202 {status:"pending"}` until decided. The replaced file is copied to the same folder first, as above |
| `POST /mac/move` `{path,to?}` | `botctl mac move SANDBOX_PATH [MAC_PATH]`: moves a finished file (up to 20 GB) from the work folder or `$TMPDIR` to the Mac, default `~/OrbitBot/<Orbi>/<name>`, never replacing one; answer `{state,path,message}` with `state` `waiting`, `verified`, `done` or `failed` (ADR 45). Waits up to 45 s, then the server goes on by itself. Refused: links, chat attachments, other folders, places whose files start by themselves, Brain notes |
| `POST /mac/ui` `{tool,args,purpose?}` or `{describe?}` | `botctl mac ui status\|tools [TOOL]\|call TOOL [JSON] [--purpose WHY]`; the driver's JSON unchanged. A tool call holds the Mac screen for that Orbi until 60 seconds after its last call; another Orbi gets `409 mac_busy` (`describe` and `status` are free). A click, key or value with an `element_token` or a point is judged by the element's real name too, as the Orbi's last looks at the window gave it, not only by `purpose`. Any action in a terminal answers `403 use_mac_run`; `type_text`, `press_key`, `hotkey` and `set_value` without a program the Mac knows answer `403 name_mac_window`. In a chat program Return, `action:"confirm"` and a text with a line break ask like its send button, in a mail program ⇧⌘D and ⌘Return. When the user takes longer than 3 seconds to answer the card, the server reads the window again: the action goes to the same element with its new token, or answers `409 mac_changed` when it is gone, there are several or the window has another title |
| `POST /mac/steps` `{app,window?,steps:[…]}` | `botctl mac steps '<JSON>'` ([ADR 36](adr/0036-fast-computer-use.md)); 1 to 10 steps in one window, at most 60 seconds, see [below](#steps-on-the-mac) |
| `POST /mac/steps` `{seen:id}` | `botctl` sends it once it has the answer of that batch; `{"ok":true}` |
| `POST /mac/operate` `{goal,app,window?,values?:{name:text}}` | `botctl mac operate "GOAL" --app NAME [--window TITLE] [--value name=text]…`; a small model without tools proposes steps, the server runs them like `POST /mac/steps`, at most 8 rounds, 40 steps and 110 seconds. Answers `{status:"done"\|"handover",goal,done:[sentence],unclear:[sentence],open,reason,why,report,seen,screen:{app,window,elements:[line],cut},rounds,model}`; `seen` is the text the server itself found in the window as the proof (not there before the steps, there after them; `$name` for a value), `null` when only the model says that the goal is reached. Each batch runs only in the window the model saw; a dialog of the app is shown to it in the next round. Steps of earlier calls in the same order are known to the model, and unclear ones stay in `unclear`. On `handover` (exit 1) the Orbi goes on itself in the same turn. `reason`: the words of `/mac/steps` (`risky`, `private`, `window`, `busy`, `stopped`, `mac`) or `off`, `no_model`, `model_failed`, `invalid`, `unsure`, `repeated`, `unchanged`, `empty`, `limit`. The model sees the names of `values`, never their text; only these and texts in quotation marks in `goal` are typed. `report` and `screen` are data from the screen. An error of the Mac before anything ran comes as that error. `ORBITBOT_OPERATOR=off` in the server's environment switches it off (`handover`, `off`) |
| `POST /screen/check` `{action:"key"\|"type"\|"click"\|"shot"\|"displays",arg?,mode?:"mac"\|"x11"}` | `botctl screen key\|type …` calls it before it acts, and in Mac mode every `screen` action does (`mode:"mac"`; in a relayed turn it asks the user, `403 relayed_private`; `mode:"x11"`, the sandbox's own screen, is never gated that way); `{"allowed":true}`, or `403` when it was denied or nobody decided in time, as for `/mac/ui`; `click` and `shot` are always allowed |
| `POST /check-tool` (hook JSON) | `botctl check-tool`; fail-closed pre-tool check; uncovered sends become drafts |

Every Orbi route that waits for an approval card answers an open card with
`{"status":"pending","message":"Noch keine Entscheidung. Beende deinen Turn; die Entscheidung kommt als [event]."}`
and a refused one with `{"status":"denied","message":"Abgelehnt. Tu es nicht."}` (the login
route's refusal text names the login). The JSON routes (`approve`, `plugins/run`,
`secrets/browser-login`) answer both with `200`; the `/mac/*` routes use `202` and `403` (a click or a key answers `403` when nobody decided in time: its card is `expired`, a later yes does nothing)
instead, because `mac/pull` answers with file bytes and a non-2xx status is how `botctl`
tells a refusal from a file.

The `/mac/*` routes answer `503 {"error":"Mac not connected"}` when no Mac is connected. When that stops a turn that serves the user, the server wakes the Orbi once with an event after the Mac is back (nothing in the API; see [ADR 9](adr/0009-orbi-controls-the-mac.md)).
Everything on the Mac is allowed without a card except sending in the user's name, buying or
paying, permanent deletion (`rm`, `find -delete`, emptying the Trash), overwriting an existing
file (deletion, too: the old content is gone) and account or security settings. For those the server makes an approval card. A shell command (`mac run`) skips the
card when the user's current request names the action (same rule as `check-tool`); a GUI action
(`mac ui call`) always gets a card, whatever the user wrote. Overwriting is found like this: a shell command that writes with `>` (not `>>`), `: >`, `tee`
(not `-a`), `cp`, `mv` or `install` onto a path, and `mac push --overwrite`, make the server run a
small existence check on the Mac first (read-only, never the Orbi's text); only when the target
exists, or when the target cannot be told from the text (a variable, a glob, `-t`), the card
`mac_overwrite:loeschen` appears. No quote of the user's message and no rule waives it. A command that cannot be read
before it runs (`eval`, a command name from a variable or `$(…)`, text piped or redirected
into `sh`/`bash`/`zsh`) always asks on `mac run`. `botctl screen key` and `botctl screen type` (the Orbi's own X11 desktop or the SSH Mac's screen) ask the server first through `POST /api/orbi/screen/check`, for every program (not only those with a pre-tool hook), and are judged like `mac ui` (`press_key`, `type_text`); a click by coordinates and a screenshot never ask. On the SSH Mac `botctl screen shot [DISPLAY]` takes a screenshot of display N (0 is the main display) and `botctl screen displays` prints `[{index,main,x,y,width,height}]` (points in the click space), both through the Mac app's bridge after the server's `/screen/check` allowed them. Without a decision the answer is `202
{"status":"pending","message":…}` and `botctl` exits 1; a refusal is `403
{"status":"denied","message":…}`. Nothing is forwarded to the Mac in either case. A deletion or replaced file without `why` (at least 10 characters) is refused with `403` and makes no card. Reading,
`pull`, `push` and `mac ui` discovery tools never ask. `botctl check-tool` does not ask a
second time for a lone `botctl mac …` call or a `botctl screen` call; a chained command is still checked.

`botctl browser <agent-browser args…>` is a local command using the Orbi's private
browser profile, not an HTTP route. Final harness text stays internal except for the
single fallback on a turn the user started with no visible output.

### Reply limits and files

`POST /api/orbi/say` allows four ordinary interim messages per direct request, including its
continuations. A user message, routine or check-in can start a request. Delegated `[agent]`
turns have no such budget. A group request counts each member separately. Files and direct
failure notices can pass the cap. A held text returns `200 {ok,held:true,reason,message}` with
`reason:"budget"` or, for repeated text, single words and bare announcements, `"narration"`.
The server keeps budget-held texts and refused finals so it can post the last one if no final
arrives ([ADR 23](adr/0023-chat-as-messages.md)).

In a direct chat, `final:true` marks a result. A second final of the same turn (or one the server asked
for) replaces the previous final under the same id until the next user message; a final of a later
turn with other content is a new message. A question at the end of a direct message can return
`400 question_needs_a_card`. The server can also refuse a final once with `400` for unfinished work
(`answer_looks_unfinished`) or an outstanding delegation (`answer_waits_for_handoff`). A follow-up
check can queue a hidden `event` with `continues` and `textCheck:true` up to twice per request.

`attachments` takes up to ten ids uploaded by the Orbi via `POST /attachments`. During an
`[agent]` turn the asker gets a copy too. Check images stay stored but hidden unless `show:true`
is set. The response includes `kept` and `message` for hidden images or `duplicates` (some files left out) and `message`
for [duplicate files](#attachments). With no remaining files or text the response is still
`200` with `ok:true` and nothing is posted.

`newTopic:true` (`--new-topic`, also at `POST /api/orbi/show`) says that the user began something that has nothing to do with the
talk before. It changes nothing in the answer; the session is summed up earlier ([ADR 50](adr/0050-quiet-summaries.md)).

`botctl` sends `X-Botctl-Features: final,step7`. Older clients without `final` bypass the direct
reply budget. Prompt modules starting with `<!-- feature: step7 -->` load without that line
only when every Orbi that has called reports `step7`.

## Step 4 additions

All routes below are authenticated user routes. Orbi look, settings, instructions,
search and the other additions are described here.

### Steps on the Mac

A step is one of

- `{"do":"click","role","name"}`
- `{"do":"type","role","name","text","replace"?}`: `text` up to 2000 characters without a line break or tab. A field that
  holds the text already is done without typing; one with other text needs `"replace":true`.
- `{"do":"key","key"}`: `tab`, `shift+tab`, the arrows, `escape`, `pageup`, `pagedown`, `home`, `end`; `backspace`
  only right after a `type` and `return` only right after a `type` into a search field. Any other key stops the batch as `risky`.
- `{"do":"scroll","direction","amount"?}`: `up` and `down` by pages, `left` and `right` by lines; 1 to 50, default 1.
- `{"do":"wait","text","seconds"?}`: until the text is in the window, 1 to 10 seconds, default 5.

`app` is the whole name of the app, `window` a part of the title; without it the front window counts. `role` is a role of
the element list (`AXButton`) or a word for it (`button`, `textfield`, …), `name` the whole name: upper and lower case and
the kind of space do not count, a part of a name never fits. Wrong input is `400` with the number of the step and
nothing runs.

Answer: `{id,done,ran:[{n,state}],notRun:[n],why,reason,screen}`. `state` is `done`, `failed` (surely did not happen) or
`unclear` (may have happened: look first). `screen` is the window after the last step:
`{app,window,truncated,elements:[{role,subrole,name,value,secure,enabled}]}`, at most 60 elements, texts cut at 120
characters, stored secrets masked, never the value of a password field. The batch stops at the first step that may not run
or did not work; `why` says it in a sentence and never quotes a typed text; `reason` is one of

| `reason` | Meaning |
| --- | --- |
| `risky` | The real element, or the key, needs a call of its own over the usual gate. In every approval mode. |
| `missing`, `ambiguous` | No usable element with this role and name, or several; `ambiguous` also for several fitting windows |
| `window` | The window is gone, covered by another one, on another desktop or the screen is locked |
| `private` | An app with personal data (Notes, Calendar, Reminders, Photos, Messages, Mail, Contacts, …), never in a batch: single `POST /mac/ui` calls, with their approval. Terminals are closed for those too |
| `has_text` | The field holds other text and `replace` is missing |
| `busy`, `stopped` | Another Orbi drives the Mac; the turn was stopped, paused or taken over |
| `timeout` | The text of a `wait` did not come, or the 60 seconds are over |
| `mac`, `unclear` | The step did not work on the Mac; it is not known whether it did |

A batch goes on when the connection to `botctl` breaks, until the turn ends. When its answer was never confirmed with
`{seen:id}` and the same batch comes again (same order, or within an hour), nothing runs: the answer is the old result
with `"repeated":true` and a fresh `screen`.

### Orbi appearance and settings

- **Bot** gains `figure` and `color`. `figure` accepts `strobi`, `freddy`, `citrus`, `nova`,
  `rundi`, `sunee`, `kirby` (shown as "Puffee"), `cloudee`, `cubee`, `onee`, `rauti`, `trixi`, `tropi`,
  `mopsi`, `dosi` or a legacy alias `erdi`, `marsi`, `sati`, `jupi`, `mondi`, `veni`,
  `nepi`, `urani`, `pluti`, `universi`. `color` is `#rrggbb` or `null` for the figure's
  theme colour. `POST /api/bots` and `PATCH /api/bots/:id` accept both fields. Without them a
  new Orbi gets a figure and a colour no other Orbi has together, the least used first. Existing
  Orbis get the old browser default (primary: `strobi`, others by id hash; an old `citrus`
  primary is migrated to `strobi`).
  Browser-owned looks migrate once with `POST /api/migrations/browser`
  `{looks:{<botId>:{shape,color}}}` (the old `orbi-look` localStorage value). It returns
  `{ok,migrated}`; unknown Orbis and invalid looks are skipped, and later calls return
  `migrated:false`. Afterwards the API is authoritative.

| Method and path | Body / query | Response |
| --- | --- | --- |
| `GET /api/settings` | | `Settings` |
| `PUT /api/settings` | Any subset of `Settings`; omitted fields stay unchanged. An Orbi (`botctl app`) never sends `brain` or `approvalMode` | Updated `Settings` |
| `GET /api/run-limit` | | `{limit,chosen,serverDefault,recommended,warnAbove,cores,memoryGb}`: how many turns run at once, see below |
| `GET /api/instructions` | | `{text}`: the user's own instructions (Settings → Personalisierung); `""` until set |
| `PUT /api/instructions` | `{text}` (at most 8000 characters, else `400`) | `{text}` after the atomic write |

**Orbis at once.** `maxConcurrentRuns` in the settings is a whole number from 1 (no upper
bound) or `null`. `PUT /api/settings` applies it at once: waiting turns start, running ones are
never stopped. `null` (the default, also after "reset settings") means the server's
`MAX_CONCURRENT_RUNS`; a number wins over that variable, also after a restart.
`GET /api/run-limit` reports `limit` (the number that counts), `chosen` (the setting),
`serverDefault` (the variable, default 2) and, from the computer the Orbis run on (`docker info`,
over SSH or this machine), `cores`, `memoryGb` and `recommended`: the smaller of cores /
`SANDBOX_CPUS` and (memory − 1 GiB, on a Mac without Docker 4 GiB) / `SANDBOX_MEMORY`, at least 1.
`warnAbove` is twice that; the app warns above it and saves all the same. The last four are
`null` when the computer does not answer within 5 seconds.

The instructions are stored in `INSTRUCTIONS.md` in the data directory, never in an
Orbi's folder, and are separate from the shared `USER.md` that the Orbis write to. They
are appended to every Orbi's system prompt as the last section, so on a contradiction the
user's words win. Changing them sends an `instructions` event.

- **Settings**: `{name,occupation,language,replyLength,theme,accent,reduceMotion,sound,
  defaultHarness,approvalMode,notifications,pins,archived,orbiCategories,sidebar,brain,dictationOn,maxConcurrentRuns,setupDone}`. `dictationOn` (`server`, `mac` or `null`: not chosen yet) says where the chat recognises dictation; with `mac` a recording is never sent to the server. The nightly upkeep of `MEMORY.md` and `USER.md` (ADR 41) follows the check-in switch. `approvalMode` (`ask`, `auto` or `all`, default `auto`) is what a new Orbi copies; changing it moves every Orbi whose `approvalModeOwn` is `false` (each is pushed again). `language` is `de` or `en` (the app language: Orbis reply in the language of the user's latest message and fall back to it only when that is unclear); `replyLength` is `short`,
  `medium` or `long`; `theme` is `system`, `dark` or `light`; `accent` is `#rrggbb`;
  `reduceMotion` is `system`, `on` or `off`. `defaultHarness` is the program new Orbis start
  with (`claude`, `codex`, `cursor`, `antigravity`) or `null` for the server default;
  `GET /api/state` returns the effective one: a choice that is not installed on the computer falls back to the server default. `language`, `replyLength` and `occupation` are
  added to every Orbi's system prompt. `notifications` is
  `{enabled,direct,group,routine,approval}` with booleans. `pins` contains chat keys
  `bot:<id>` or `group:<id>` in display order; `null` (the default, also accepted by `PUT`)
  means the default pin, the main Orbi. `orbiCategories` (default `[]`) are the user's own groups of
  Orbis in the sidebar, in their order: `[{id,name,collapsed,botIds}]`, at most 50 (`id` 1..64 of
  `A-Za-z0-9_-`, `name` 1..60 characters, at most 500 Orbis each, else `400`). A `PUT` replaces the
  whole list. With `orbiCategoriesBase` (the list the change was made on) it answers `409`
  `categories_changed` once the stored list differs, so a second device is never overwritten: read the
  settings, make the change again and retry. Without it the list is just replaced. An Orbi is in one category at most (the first that names it); unknown and deleted Orbis
  drop out, the category stays. `archived` (default `{}`) maps the chat keys of archived
  chats to the time of the chat's newest message when it was archived (milliseconds since 1970, 0 for a
  chat without messages), at most 200; a `PUT` replaces the whole map, so `{}` restores every chat. The
  app leaves an archived chat out of the sidebar (the search still finds it) until a message newer than
  that time comes in, which brings it back without another `PUT`. A key of a chat that does not exist
  is dropped instead of failing, and so is the mark of a chat whose newest shown message (its
  `lastMessageAt`) is already newer; both are dropped before the limit of 200 is checked. A key or time of the wrong form (`bot:` without an id, an id over 100 characters, a negative time) is refused with `400`, even for a chat that exists. Clearing a chat's messages drops such an outgrown mark too, so the
  empty chat stays in the sidebar; a chat that is still archived when it is cleared stays archived. A
  group's `lastMessageAt` leaves out its status questions and answers (`kind` `status_ask`, `status_answer`) and the hidden line of a silent routine. `sidebar` is
  `{collapsed:boolean,width:260..440,panelWidth:300..520}`. `brain` is `null` (the default: no folder) or the path of the user's Brain folder on the Mac, absolute or starting with `~/`, 1..1024 characters, no `..` segment, no NUL or line break (else `400`); `null` disconnects the folder ([ADR 28](adr/0028-brain-folder.md)). Only pins in the request are
  checked (unknown chat: `404`); deleting an Orbi or group removes its pin and its archive mark and sends `settings`.
  `settings.name` (or `USER_NAME`, which has no default) is the name in `GET /api/state` and in every Orbi's prompts and messages; the prompt library's placeholders `{{USER}}`, `{{USER_AKK}}`, `{{USER_DAT}}` and `{{USER_GEN}}` are filled with it, and without a name Orbis say "der Nutzer". `me.name` is `""` until a name is set; a `PUT` with an empty name is `400`.
  Stored settings are merged over the defaults, so keys added later read their default.
- **`setupDone`** is `false` only on a brand-new installation; existing installations
  migrate to `true` on start. While it is `false`, Orbis that the user creates (including the
  auto-created primary) hold their `[first run]` greeting. The app's first-run setup may
  rename that Orbi and then sends `PUT {setupDone:true}`, which releases every held greeting
  once.

| Method and path | Body / query | Response |
| --- | --- | --- |
| `GET /api/bots/:id/memory` | | `{text,user,changedAt}` (`changedAt`: ms of the last write to either file, `null` without them): `text` is the Orbi's private `MEMORY.md`, `user` the shared `USER.md` (what every Orbi knows about the user; the memory page shows both). Plain files only, vault values masked, at most 200 000 characters each |
| `GET /api/memory/trash` | | `{entries:[{id,bot,name,text,replacement,reason,removedAt,expiresAt}]}`: what the memory upkeep removed in the last 30 days, newest first (ADR 41). `bot` and `name` are `null` for an entry of the shared `USER.md`; `reason` is `duplicate` or `outdated` (a finished step of the work log); `replacement` is the line that stands for it; texts are masked. A deleted Orbi takes its entries with it. Bridge class: never |
| `DELETE /api/memory/trash/:id` | | Removes that entry for good and answers like `GET`. Bridge class: never |
| `POST /api/memory/trash/:id/restore` | | Puts that entry back under its heading and answers like `GET`; the upkeep leaves it alone from then on. `404 memory_entry_gone` when it is no longer kept, `409 memory_busy` while the Orbi of that file works (the event `memory_care` follows a change). Bridge class: never |
| `GET /api/memory/summary` | | `{running,startedAt,error,last}`: the last finished summary and whether a new one runs. `last` is `{text,now,orbis,model,harness,at,readAt}` (`at` in ms; `readAt`: when the files were read, missing in older ones) or `null` before the first one. `now` is one or two sentences on what matters right now; `orbis` is `[{botId,line,keyword,text}]`: what each Orbi looks after (a sentence starting with the verb), a keyword and what it knows. Both come from the same run; they are empty when the model gave nothing usable and missing in a summary stored before them, so a client falls back to `text`; it is kept in the `meta` table (key `memory_summary_last`), so it survives a restart, and only a finished run replaces it. Deleting an Orbi (`DELETE /api/bots/:id`, also through `botctl`) removes it, because it holds what that Orbi knew: `last` is `null` again and the event `memory_summary` is sent. `running` is `true` while a run started with `POST` works, `startedAt` is its start (ms) or `null`. `error` is `{code,error,at}` of the last failed run or start until the next start, else `null`: `summary_failed`, `summary_timeout`, `summary_no_model`, or `summary_interrupted` ("Die Zusammenfassung wurde unterbrochen. Starte sie neu.") for a run that ended without a result although nothing failed: the server restarted during the run (its start is kept in the `meta` table under `memory_summary_run` until it ends; a start left over at boot becomes this error, unless the summary in `last` is from that run), the start was dropped on the way, or an Orbi was deleted during the run (its text is not stored, it may hold what that Orbi knew). `summary_interrupted` is never the answer of a request. `error` is kept in memory only. A client that watched a run counts it as finished only when `last.at` is at least that run's `startedAt`. Bridge class: never |
| `POST /api/memory/summary` | | `202 {running:true,startedAt}`: starts one combined summary in the background and answers at once; the run goes on, stores its text and ends even when the request, the page or the app is closed. Start and end each send the SSE event `memory_summary`, also a start that fails on the way (no model); the text is read with `GET`. Material: every Orbi's `MEMORY.md` and the shared `USER.md`, exactly as `GET /api/bots/:id/memory` reads them (vault values masked; each file cut so the prompt stays under 90 KiB). The text is one summary for all Orbis together, ordered by topic (for example "Über dich", "Vorlieben und Regeln", "Projekte und Arbeit"), not one section per Orbi; what several Orbis know appears once, and an Orbi is only named where it matters. With every file empty it is one line. German, English when the setting `language` is `en`. Written by one plain run of the program without tools, session, hook or write access, in an empty temporary folder (Docker: a throwaway container with the sandbox limits, read-only when a sign-in home is mounted), at most 120 s; answer cut at 16 000 characters. Model: the newest Sonnet of Claude Code when it is installed and signed in (or has its own key), else the newest model of Codex whose id contains `-sol`; otherwise `503 summary_no_model` and nothing starts. One at a time: `409 summary_busy`. A failed run (`summary_failed`, also an answer over 200 000 bytes, which stops the run) or a run over 120 s (`summary_timeout`) is reported in `GET`'s `error` and keeps the last summary. A restart of the server ends a running summary without a result; after the boot `GET` reports it as `summary_interrupted` and keeps the last summary. Bridge class: never (it shows every Orbi's memory) |

### Chat additions, reactions and search

| Method and path | Body / query | Response |
| --- | --- | --- |
| `DELETE /api/bots/:id/messages` | | `{ok,kept}` clears that direct chat; the order cards of orders still `approved`, `paying`, `waiting_3ds` or `unknown` and the cards of pending approvals stay (`kept`, also in the `messagesCleared` event). It also deletes the session files the AI programs keep of this chat (where the Orbi has a home of its own, not over SSH), its work log and its decided approvals (not those of orders and purchase permissions), and resets the task note, unread count and direct AI session. `409 orbi_working` during active or queued work (even if paused), an open plan or handoff, Mac wait, takeover, reset or deletion. |
| `DELETE /api/groups/:id/messages` | | `{ok}` clears the group history and the members' hidden turns, resets each member's session in that group and deletes its files, and the work log and decided approvals of this group. Active or queued group turns and an open group mission return `409 group_working`. |
| `POST /api/messages/:id/reactions` | `{emoji}`; toggles the user's reaction | `{reactions:[Reaction]}` |
| `GET /api/search` | `q=<1..200 chars>&limit=<1..100>` (default 30) | `{hits:[SearchHit]}`: a message that is exactly `q` first, then the newest |

`POST /api/bots/:id/messages` additionally accepts `replyTo:<messageId>` in the same chat.
**Message** and **GroupMessage** gain `replyTo:null|<messageId>`, `reactions:[Reaction]`
and `attachments:[Attachment]`. Direct and group message POST bodies also accept
`attachments:[<attachmentId>]`. A **Reaction** is `{emoji,count,me}`; `me` identifies
the user's own reaction. A **SearchHit** is
`{kind:"message",chatType:"bot"|"group",chatId,message}` and includes direct and group
history, case-insensitive; exact, then prefix, then substring matches, newest first. Internal
wake/event turns are not searched. Message ids are unique across both chat types; existing
installations renumber group messages once on start. Direct attachments must belong to that
Orbi; group attachments to a member. At most 20 per message. An emoji is 1–8 characters
without letters, digits or spaces.

### Usage

### Provider limits

`GET /api/provider-limits` returns `{providers:[{harness, windows:[{kind, label, usedPercent, resetsAt}], limitedUntil}]}`
for `claude`, `codex`, `antigravity` and `cursor`. `kind` is `session`, `week`, `month` or `other`; `label` follows the
language setting; `resetsAt` and `limitedUntil` are milliseconds. `limitedUntil` is set while a usage limit holds an
Orbi of that program. Only what a program reported itself is kept: the `rate_limit_event` of Claude Code's stream and
the `rate_limits` of Codex's session file (read after each run). A program that reported nothing has `windows: []`;
nothing is estimated and no login is read for it. Antigravity and Cursor report no windows. A window whose time has
passed is left out; one without `resetsAt` ends a period after it was seen (session 5 h, week 7 d, month 31 d, else
24 h). A new sign-in of the program forgets its windows. The "Weiter" offer (`card.next` of the limit line) is taken
off every line once the wait ends. Bridge class: free.

When a limit holds a direct chat and another signed-in program has room, the limit line's card gets
`next: {harness, model, effort, label}`: the next program in the order above with a model about as strong. "Weiter"
sends `PATCH /api/bots/:id` with these fields; that ends the hold and the queued continuation runs once. Without a
click nothing changes. The server removes `next` when the wait is over.

`GET /api/usage?from=<ms>&to=<ms>` returns `{runs:[UsageRun],providers:[UsageProvider]}`;
with `&runs=false` only `providers`.
Both timestamps are optional milliseconds since epoch.

- **UsageRun**: `{id,botId,harness,model,startedAt,durationMs,inputTokens,outputTokens,costUsd,status}`.
  `status` describes one program invocation (`done`, `error`, `interrupted` or `null` for older rows),
  or `compact`: the quiet summary of a session ([ADR 50](adr/0050-quiet-summaries.md)), which is no run of the Orbi
  and not in the `runs` of its provider; its tokens and costs are.
  Retries count separately. This is not the completion status of a multi-step mission.
  Token and cost values are `null` when the harness does not report them.
- **UsageProvider**: `{harness,runs,inputTokens,outputTokens,costUsd,limit}`, one per
  available harness plus any other harness with runs in the window. Totals sum reported values
  and are `null` if none exist. `limit` is `null` when unavailable, otherwise
  `{kind,used,total,resetAt,error}`; `error` is `null` on success. No harness exposes a limit
  yet, so `limit` is currently always `null`.

One record is written per harness run. Input tokens include cached prompt tokens. Claude
Code reports tokens and cost, Codex tokens; other harnesses only count runs. Both count some
figures for the whole session (the cost of Claude Code, the tokens of Codex); the server stores
what the run added, and `null` for the first run of a session that is older than version 0.5.12.

### Attachments

| Method and path | Body / query | Response |
| --- | --- | --- |
| `GET /api/bots/:id/attachments` | | `[Attachment]`, newest first |
| `POST /api/bots/:id/attachments` | `?name=<encoded filename>`; raw file bytes and their `Content-Type` | `201 Attachment`; stored in that Orbi's workspace |
| `GET /api/attachments/:id` | optional `Range: bytes=a-b` | Original bytes with stored content type and safe `Content-Disposition` (inline for images, video, audio and PDF) and `Content-Security-Policy: sandbox; default-src 'none'` (a PDF without `sandbox`, which Safari and Chrome need to show it in a frame); a single byte range answers `206` with `Content-Range`, so browsers can play videos |
| `GET /api/attachments/:id/original` | | `{path}`: where on the user's Mac the original of a card lies ([ADR 43](adr/0043-result-files-as-cards.md)); `404` for a file without one. Read by the Mac app, which checks the file itself |
| `GET /api/attachments/:id/preview` | | An HTML file as a running page for the frame of the preview ([ADR 51](adr/0051-html-files-run-in-the-preview.md)): `text/html` with a sandbox and a policy without any network in the answer itself, and a small script in front of the page. `400 preview_not_html` for another file, `403 preview_frame_only` when a browser opens the address as a page of its own |
| `DELETE /api/attachments/:id` | | `{ok}`; later message copies retain their metadata; a folder is removed with everything in it |
| `POST /api/bots/:id/folders` | `?name=<folder name>` (a plain name, like a filename) | `201 {uploadId}`; opens a folder upload |
| `PUT /api/bots/:id/folders/:upload/files` | `?path=<relative path with />`; the file's raw bytes (at most 25 MB, may be empty) | `{stored}`; `false` for a path the server leaves out (see below) |
| `POST /api/bots/:id/folders/:upload/done` | | `201 Attachment` of type `inode/directory` with `files`; sent over the `attachment` event |
| `DELETE /api/bots/:id/folders/:upload` | | `{ok}`; cancels the upload and removes what it stored |

A **folder** ([ADR 27](adr/0027-folder-attachments.md)) is one attachment: `mediaType` is `inode/directory`, `size` the sum of its
files and `files` their number (the field is absent on a file). It counts as one of the 20 attachments of a message. The browser
sends it file by file (open, `PUT` every file under its relative path, `done`); the files lie in a staging folder
`DATA_DIR/uploads/<upload>/` that no Orbi can reach and move into the Orbi's `attachments/<id>/<Name>/` in one step at `done`, so the Orbi
sees the real tree. Empty folders are not sent. A `path` is plain relative: no `..` or `.` part, no leading `/`, no `\`, no control character
or NUL, no drive letter (`C:`: one ASCII letter and a colon), no empty part, at most 200 characters and 255 bytes per part (the folder name too), 1024 bytes and 32 levels; a link is never followed. At most 1000
files and 500 MB per folder. The server leaves out (answers `stored:false`) any path with `.git`, `node_modules`, `.DS_Store`, `__MACOSX`,
`Thumbs.db`, `.env` or `.env.*` in it; `target/`, `dist/` and `.venv/` are kept. The name of the folder itself is not checked against that list: the user picks it on purpose, so a folder called `node_modules` can be attached (only what is inside is filtered). Open uploads live in memory: a restart or 30 minutes without a new file end
them (`upload_unknown`; every stored file counts as a sign of life, so a slow upload keeps running), and leftovers in `uploads/` older than 2 hours are removed. A folder has no download (`400 attachment_is_folder`)
and cannot go out in a draft (`400 draft_attachment_folder`). In a group, the other members get a copy of the plain files: the copy reads the source folder by folder through open handles (`openat`, `O_NOFOLLOW`), so a link is never followed anywhere on the path, also not one swapped in while the copy runs; it is built in `DATA_DIR/uploads/` (out of every Orbi's reach) and moved into the member's `attachments/` with one `rename`, so a failed copy leaves no half tree and the member cannot redirect the writing. When a copy fails, the member's prompt says so ("konnte nicht für dich kopiert werden"). A folder shown in a `botctl ask` is not passed on; the asked Orbi is told so. Error codes:
`folder_name_invalid`, `folder_path_invalid`, `folder_empty` (400), `folder_too_many_files`, `folder_too_large` (413),
`folder_path_exists` (409), `folder_still_writing` (409, `done` before the answers of all files), `folder_busy` (429, 16 open uploads, 2 per Orbi), `upload_unknown` (404, also for another Orbi's upload).

**Attachment** is `{id,botId,name,mediaType,size,files?,createdAt,macPath?,onlyOnMac?}`.
`macPath` is where the original lies on the user's Mac, `onlyOnMac` that the server holds no bytes of it
(`GET /api/attachments/:id` answers `409 file_only_on_mac`, `DELETE` removes the entry only). The server sets
both itself, after a turn, from the paths the Orbi's chat messages name
([ADR 43](adr/0043-result-files-as-cards.md)); the changed message and an `attachment` event follow. A missing or generic
(`application/octet-stream`) `Content-Type` of an upload is replaced by the type of the file name (`text.rs::media_type_for`): `.diff` and `.patch`
are `text/x-diff`, `.tsv` is `text/tab-separated-values`, source files and settings files are `text/plain`, office files get their real types.
The chat opens text types (`text/plain`, `text/markdown`, `text/csv`, `text/tab-separated-values`, `text/x-diff`,
`application/json`) as a read-only preview of the first MiB (a `Range` request); a header that says something else is kept.
A reply that only names a file (a chip `[x](datei:/pfad)`, a path, a `file://` link) attaches nothing any more (D26): files reach the chat only
through `botctl say --file`. A file whose content (SHA-1, any name) went into the same chat in the last 15 minutes, at or after the latest message of the user, is not attached again:
the chat is the direct chat with every message (user uploads and the files inside an uploaded folder included) or, in a group turn, all
messages of the group. What was shown before the user's latest message may be sent again on request; in a handoff turn (the Orbi works for another Orbi) the asked Orbi's own chat does not count; two equal files in one `say` are sent once. Folder contents are read without following links and only for files of a size that one of the sent files has. Uploads are limited to
25 MiB; `name` is a plain filename (no slashes or control characters). Files are private to the
owning Orbi and stored as `<id>.<ext>` in `attachments/` of its private folder (local:
`DATA_DIR/bots/<id>`, Docker: `/orbitbot`). A direct message with attachments tells the Orbi
each file's path. In a group, each member that takes the turn gets its own copy in its private
folder and the path in its prompt. For an SSH computer each turn transfers a snapshot of the referenced files. Downloads send
`X-Content-Type-Options: nosniff` and a sandbox CSP. Images render inline; HTML is served as
`application/octet-stream` and as a download, and runs only through `/preview`. A frame that leads itself to any address of the
server (`Sec-Fetch-Dest: iframe` and a `Sec-Fetch-Site` other than `same-origin`) gets `403` before the login is looked at.

### New SSE events

| Type | Fields | Meaning |
| --- | --- | --- |
| `settings` | `settings` | Settings changed |
| `instructions` | `text` | The user's own instructions changed |
| `changed` | `area` | A list of the settings changed and should be read again: `checkin` (`GET /api/checkin`), `rules` (`GET /api/approval-rules`), `vault` (`GET /api/secrets`), `skills` (`GET /api/skills`) or `mcp` (`GET /api/mcp`). The event never carries names or values |
| `messagesCleared` | `chatType,chatId` | A direct or group chat was cleared |
| `cart` | `botId,cart` | The cart of a direct chat changed; `cart` is the answer of `GET /api/bots/{id}/cart` |
| `reaction` | `chatType,chatId,messageId,reactions` | Reactions changed |
| `attachment` / `attachmentDeleted` | `attachment` / `attachmentId,botId` | Attachment added or deleted |
| `usage` | `run` | A run's usage record is complete |
| `memory_care` | | The memory upkeep changed a file, or an entry was brought back (`GET /api/memory/trash`) |
| `memory_summary` | `running,startedAt,error,lastAt` | A memory summary started or ended (also a start that failed on the way), or the stored one was removed because an Orbi was deleted (`GET /api/memory/summary` has the text; the event carries none). `lastAt` is the `at` of the last finished summary or `null` |

Existing `bot`, `message` and `groupMessage` events carry the new object fields.

## Step 7

Filled by the step 7 tracks ([ADR 29](adr/0029-step-7-scope.md), [ADR 30](adr/0030-routines-buy-within-limits.md)). Each track writes only into its own heading.

### Blocks

### Mail triggers

"Bei neuer Mail" ([ADR 29](adr/0029-step-7-scope.md) D5-D7, D23). A routine can start from a new mail instead of a schedule.

- `POST /api/bots/:id/routines` and `PATCH /api/routines/:id` take `trigger: {kind:"mail", toolkit:"gmail"|"outlook", accountId?, accountEmail?, from?:[glob], subject?:text, onlyIf?:text}` instead of `cron`/`at`; `trigger:null` in a `PATCH` goes back to a schedule (a `cron` or `at` is then needed). `subject` is one text (a list is `400 mail_trigger_invalid`). `from` globs match the whole address or a domain (`@firma.de`, `*@firma.de`). Without `accountId` the first active account of the toolkit is used; `accountEmail` is read from the account, not from the request. A routine with a trigger has no `nextRunAt`, is refused in a group (`mail_trigger_invalid`) and is never started by the clock; `enabled:false` pauses polling and resuming starts from "now" (no backlog). The Routine object carries `trigger` (`{kind,toolkit,accountId,accountEmail,from,subject,onlyIf,status,error}`; `error` is also "Postfach-Adresse unbekannt" while the own-address guard has no address; `status` is `active`, `paused`, `error_auth`, `error_quota` or `error_upstream`). `botctl routine add|update` never takes a trigger.
- The server polls the account through Composio every 2 minutes from 07:00 to 22:00 server time and every 10 minutes otherwise (`MAIL_POLL_SECONDS` overrides, for tests). After an error the wait doubles from 2 to 30 minutes. A lost account (`error_auth`) posts one connect card (or, if no card can be made, one line), a used-up quota (`error_quota`) one line (at most one in 6 hours, also when good polls come in between); both clear on the next good poll (an auth error also looks for a new active account of the same toolkit: the one with the same address first; another address only when it is the only active account, and one line names it. With several other accounts the trigger waits and nothing is read from a mailbox the user did not agree to). After an outage of the server itself (the poll was due more than three intervals ago) only the 5 newest mails that would start a run (new, not skipped by a filter or as own or automatic mail) are read, as after an error. A poll reads the 10 newest mails, and the 50 newest when more than 10 came; older ones than those are not read. The chat then says so (one line per hour), and after an outage the count reads "Mindestens N".
- Each mail is recorded once (`mail_events`, unique per trigger and mail id; kept 30 days, the newest ones a poll reads again for longer). Skipped before any run: mail from the connected address, auto mail (a header `Auto-Submitted` other than `no`, read from `headers`, `internetMessageHeaders`, `message_headers` or `payload.headers`), filters, more than 5 queued runs or 30 mails an hour (one quiet line per hour), and after an outage all but the 5 newest of the mails that are left after these rules. A started run is a normal routine run (`trigger:"mail"`) whose text carries the mail as untrusted data (`<untrusted_data_webhook>` with `source`, `eventId`, `from`, `subject`, `receivedAt`, `body`, at most 20000 characters). The chat shows one line `Neue Mail` (`from · subject`). With `onlyIf` the Orbi is told to answer `STILL` when the condition does not hold: the line is hidden and the run is `skipped`, whether the Orbi ends its turn with `STILL` or says only `STILL` with `botctl say` (that text is not posted), but only when the run put nothing else into the chat (a text or a draft the user saw keeps the run `done` and the line).
- `GET /api/routines/:id/mail-events` answers `{trigger, events:[{id,from,subject,receivedAt,outcome}]}` (`outcome`: `run`, `still`, `duplicate`, `loop`, `auto`, `filtered`, `dropped_cap`, `dropped_backlog`); `404 mail_trigger_unknown`.
- `POST /api/routines/:id/mail-poll` polls now: `{ok, seen, started, skipped, status}`. `seen` counts the mails this poll read for the first time (the newest mail of the last poll is read again and not counted), `started` the runs they started, and `skipped` says why the others started nothing: outcome word → count (`loop`, `auto`, `filtered`, `dropped_cap`, `dropped_backlog`; empty `{}` when nothing was skipped). A skipped mail from the account's own address that the filters would have let through also posts one quiet line per hour in the chat ("Eigene Mail übersprungen"), like `dropped_cap` ("Mails übersprungen"). User only; `botctl app` refuses it for every Orbi (a mail run steered by a mail must not use up the quota).
- `POST /api/orbi/draft` takes `replyTo:<eventId>` (`botctl draft --reply-to <eventId> "<body>"`): the server sets the recipient (the sender of that mail; with Gmail its one `Reply-To` address), `Re: <subject>`, and the sending action (Gmail thread reply or Outlook message reply, through the trigger's account); the Orbi's own `--to`, `--tool` and cc are dropped. The draft carries `inReplyTo:{eventId,threadId,messageId,from,at,quote}` and a newer draft in the same thread replaces the older one. A reply is always a draft: `botctl send --reply-to` is refused, and `POST /api/orbi/send` with `replyTo` makes a draft card too (also in a turn of the user), never a sent mail. Errors: `mail_event_unknown`, `mail_reply_unavailable`.
- Through `botctl app`, a routine with a trigger is a card ("Postfach mit Routine verbinden") unless the user's own direct turn asked for it; `GET …/mail-events` of another Orbi's routine is never bridged.

### Cart and orders

Money moves only after "Erlauben" on the order's approval card (ADR 29 D2, D3, D20). The server never
treats an order as allowed without the card. Orbi routes (`botctl cart|order|parcel`), German errors:

- `POST /api/orbi/products` `{pages: [...]}` (`botctl product URL…`, at most 16 MB) takes what the Orbi's browser read on shop pages
  (`bin/botctl/product.js`, several pages at once, public addresses only: [ADR 53](adr/0053-shop-pages-at-once.md)) and answers with `{message}`: the hits of a search page, or price, shop, rating, offers and
  data of product pages. The server remembers the pages for 24 hours and fills the items of a later `products` card from them
  by `url`: `price`, `was`, `shop`, `images` (up to 6), `kind`, `rating`, `reviews`, `stock`, `delivery`, `about`, `pros`, `cons`,
  `offers` (up to 8), `offerCount` and `details` (up to 20). While the Orbi has a browser, `POST /api/orbi/show` refuses a `products` card with
  a search page as `url` or with items nobody read (`card_products_unread`).
- `POST /api/orbi/cart/show` (`botctl cart show`) shows the cart card again at the end of the chat.
- `POST /api/orbi/cart` `{url, name, unitCents, qty?, variant?, shop?, image?, currency?}` puts an item
  in the cart of the direct chat; the cart block in the chat is updated in place. The same `url` and `variant`
  again adds to the quantity; with another `shop` named, that shop takes the position's place with the same
  quantity (or `qty`). Another price without a `shop` is refused (`cart_invalid`) for a position from a price comparison. `GET /api/orbi/cart`
  reads it. Errors: `cart_full` (400, a cart holds at most 30 different positions, also from a product card), `cart_invalid`, `shop_origin_mismatch`, `shop_not_here` (403, not the direct chat),
  `card_image_not_attachment`.
- `POST /api/orbi/orders` `{checkoutUrl, origin?, shop?, items:[{name, qty?, priceCents?, cartId?, variant?}], totalCents, currency?,
  paymentKind?:"screen", idemKey, addressEntry?, gift?:{recipient, message?, wrap?, deliverBy?}, expectedDelivery?, text?}`
  returns at once with `status:"pending"` and the order id. `cartId` is the `id` of the cart row an article comes
  from (`botctl cart list`); once paid, that row goes. The pay card names the `variant` (size, color); without one
  it is the row's. Without `currency` it is EUR, refused when the named rows are in another one. Any other top-level key (for example
  `deliverBy`, `address`, `shopName`) is refused with `order_invalid`, so a misplaced deadline never
  skips the `gift_late` check. The Wunschdatum is `gift.deliverBy` (`YYYY-MM-DD`) and needs
  `expectedDelivery` (`YYYY-MM-DD`). `shop` is the shop's name for the card (default: the host);
  `addressEntry` names the address entry (default: the default address, else the only one).
  `text` (`botctl order create --text`, at most 600 characters) is the Orbi's sentence above the order block, in the same message.
  The two cards are the answer: no closing text of the turn follows, and a `say` under an open pay card is refused once
  (`pay_card_is_the_answer`, 409) unless it has a file, tells of a problem or answers words the user wrote after the card.
  The user gets an order block and a pay card (ADR 31; message card `{kind:"payCard", orderId, shop, domain,
  items, totalCents, currency, total, address, expiresAt, status, newShop, savedCard?:{entryId,label,last4,holder,brand,hasCvc},
  savedCards?:[same, the default card first], addressEntry?, addresses?:[{entryId,label,text}, the order's address first],
  gift?, deliverBy?, last4?, url?}`, 15 minutes). With `COMPUTER=mac` it has `url` (the `checkoutUrl`, always https) and
  never `savedCard` or `savedCards`; without `url` the app opens `https://<domain>`. There is no `order:` approval card any more; one still pending from
  before is decided as before. The same `idemKey` with the same items and total returns the same order; with
  other items or total it is refused (`order_state`). With another address, gift or date it is refused too, and the pay card, if still open, closes
  (order `cancelled`, card `replaced`): the Orbi orders with a new `idemKey`. A missing address gives an address form
  and `status:"address_missing"` (asked again for the same `idemKey`, the new form replaces the open one: card `replaced` with
  `replacedBy`, hidden in the app; values sent to the old one fill the new one); the server wakes the Orbi after saving, and it orders again with the same `idemKey`.
  A new order for the same purchase (the same `cartId`, or the same shop and gift recipient with an article of the same name, also to another address)
  closes an older pay card that is still open (order `cancelled`, card `replaced`); while that purchase is being paid it is
  refused (`order_state`).
  With `COMPUTER=mac` a new order is refused (`order_state`) while the user is paying another one of this Orbi.
  A successor order after `price_changed` has the key `<old order id>:r`. Errors: `order_invalid`,
  `shop_origin_mismatch` (the `checkoutUrl` is not an https address, or `origin` names another shop),
  `shop_not_here`, `gift_late` (409, the delivery date is after the deadline).
- `GET /api/orbi/orders` and `GET /api/orbi/orders/{id}` read orders. Error: `order_not_found`.
- `POST /api/orbi/orders/{id}/status` `{status, number?, tracking?, totalCents?, note?}`: what the Orbi saw.
  `paid` is accepted only after the user tapped "Fertig" on the handoff card (checked first), with
  `totalCents` equal to the approved total (required; another total makes the order `unknown`, never
  `failed`, because the money may have moved) and, with a sandbox, with the browser on the shop's
  origin (a browser that cannot be asked counts as a mismatch). `declined` and `failed` from
  `paying` also need the user's "Fertig". `price_changed` is refused once the user tapped "Fertig" or the server clicked (path B), and with `COMPUTER=mac`
  while the user is paying (`paying`, `waiting_3ds`): a new card would ask for the money twice. Other values: `declined`, `failed`,
  `waiting_3ds` (after a "Fertig" that no longer counts: the user gets a new handoff card), `price_changed` (needs the new `totalCents`; the old order never pays and a successor
  order with a new card is created), `shipped`, `out_for_delivery`, `delivered`, `problem`. Errors:
  `order_state` (409), `price_mismatch` (409), `shop_origin_mismatch`, `order_not_found`.
- `POST /api/orbi/parcels` `{carrier, number, orderId?}` starts tracking. While there is no status of the carrier yet, the answer has a `message` for the Orbi
  that nobody has looked and whether the server polls (DHL with the vault secret `dhl`). Error: `parcel_invalid`.

Order states: `awaiting_approval`, `approved`, `paying`, `waiting_3ds`, `paid`, `shipped`,
`out_for_delivery`, `delivered`, `problem`, `declined`, `failed`, `cancelled`, `expired`,
`price_changed`, `unknown` (restart or 30 minutes while paying, "Gerade nicht" after the server's click, or a paid total that differs; never retried; only the
user can settle it as `paid`, see `confirm-paid`). Every change is a compare-and-set
with a row in `order_events`.

The step that makes an order paid (`paid`, or straight to `shipped`, `out_for_delivery` or `delivered`) takes what was
bought out of the cart, once per order and in the same transaction, whoever reports it (pay recipe, the Orbi's own
browser, the live screen, the user's browser with `COMPUTER=mac`, a grant, a successor order). Other end states leave
the cart as it is. A wrong removal cannot be undone, so in doubt a row stays. A line with `cartId` takes its
quantity from that row, when it is a row of the order's shop with the line's price or a word of its name. Every other
line is matched by name among the rows that were in the cart when the order (or the one it replaces) was made and are
of the order's shop: the row's shop name is the order's shop or domain, or the row's page is on the order's site and
the name has a word of that domain. Name and variant must share a telling word (no number, unit or filler). The same
words: that row. One side saying more ("Kaffeebohnen" for "Kaffeebohnen 1 kg"): only for the same price per piece
(`priceCents`, or the total of a one-line order) and only when no other such row could be meant. Both sides saying
something else (another colour, size or article): never. The `cart` event follows and a
cart card in the chat is updated; no message is added. At the first start with this rule, orders already paid are
applied once (`meta` key `cart_paid_backfill`), and then only rows with the same words and the same price.

User routes (app and `botctl app`):

- `GET /api/bots/{id}/cart` reads the cart: `{items: [{id, name, shop, origin, url, variant, qty, unitCents, currency, image, color}], totalCents, total}`; `color` is the shop's colour for its sign. `DELETE /api/bots/{id}/cart` empties it (needs a card from an Orbi).
- `POST /api/bots/{id}/cart` `{message, card?, item, offer?, variant?, label?, url?, price?}` puts a product of a `products` card into the cart ("In den Warenkorb") and returns the cart. Nothing is written to the chat and no Orbi runs; a cart card that is there is updated. `card` is the place in a message with several cards, `offer` the place of the chosen shop in the item's `offers`; another shop of the same product takes the place of the one before; every variant keeps its quantity. A product with `options` goes in as one variant, with the `wish` the page has no choice for ("Blau · Wunsch: 42"): `variant` holds one index per option (else its `chosen`), price, page and picture are the stored card's for it, `409 cart_choose_variant` when one is missing or the combination cannot exist, `409 cart_sold_out` (also a product without a choice that its page calls sold out), `400 cart_no_price` when the page gave no price for it. `url`, `price` and `label` (the variant's words) are what the app showed: when the stored card says something else by now, nothing is put in (`cart_item_changed`, 409). Errors: `cart_item_not_found` (404), `cart_no_price` (400, not one fixed amount with its currency, like "ab 44 €"), `cart_other_currency` (400, a cart has one currency), `cart_too_dear` (400, over 50,000 a piece).
- `PATCH /api/bots/{id}/cart/{item}` `{qty}` changes the quantity (0 removes); `cart_item_not_found` (404) for an item that is gone. `DELETE /api/bots/{id}/cart/{item}` removes one.
- `POST /api/bots/{id}/cart/checkout` sends nothing: it returns `{prefill:"Bestell den Warenkorb"}` for the message box.
  "Kaufen" on a product card sends its sentence at once (ADR 31); the pay card stays the money approval.
- `GET /api/bots/{id}/orders` lists orders; `GET /api/orders/{id}` shows one with its events.
- `POST /api/orders/{id}/pay` `{totalCents, self:true}` with `COMPUTER=mac`: the user opened the shop to pay in their own
  browser. The order and its amount are checked as below, then it goes `awaiting_approval → approved → paying`, the pay
  card shows `paying`, and the handoff card (`options:["Erledigt","Gerade nicht"]`, `screen:false`, `orderId`) comes at
  once. Answer `{status:"paying"}`. The Orbi is not paused. "Erledigt" wakes it to report `paid` with the total of the
  order; "Gerade nicht" ends the order as `cancelled`. A restart leaves the order `paying`; after 30 minutes without an
  answer it is `unknown`. After "Erledigt" the pay card is `confirming`; a turn that ends without the report asks the
  Orbi once more, the next one makes the order `unknown` (never `paid`) and other purchases are free. The same article
  at that shop is refused until the user has written again. Without `self:true`, or with `card` or `savedCard`: `mac_pay_yourself` (409), nothing changes.
  On every other computer `self` means nothing.
- `POST /api/orders/{id}/pay` `{totalCents, card:{number?, expiry?, cvc?, holder?}, savedCard?, save?}`: the user
  submitted the pay card; this is the one approval of the order and amount (ADR 31). Checks: the order is
  `awaiting_approval`, has no old `order:` card, is not expired (`order_expired` 409, the order becomes `expired`),
  `totalCents` equals the order (`price_mismatch` 409), the card passes Luhn, `MM/JJ` and a 3 or 4 digit CVC
  (`pay_invalid` 400, the text never repeats a value; an expired card `pay_card_expired`). `savedCard` names a
  `payment_card` entry; one that is gone or unreadable answers `pay_card_gone`.
  `card.cvc` is needed for a new card, and for a saved card whose entry holds no code (`hasCvc` false); otherwise the
  stored code is used and a typed one replaces it. With `save:true` number, expiry, holder and code are stored
  (encrypted). Declined, failed and price-changed orders save nothing, also not a typed code. Matching numbers update
  the same entry. The last four digits alone cannot identify a card.
  The card paid with or saved becomes the default (`vault.defaultCard`), offered first on the next pay card. One compare-and-set `awaiting_approval → approved`; a
  second submit answers `order_state` 409. While another order of the same Orbi is `approved`, `paying` or `waiting_3ds`
  (or its form is still being emptied) the answer is `payment_busy` 409, during a lesson on the live screen
  `recording_active` 409, and this card stays open (not with `COMPUTER=mac`, where the user's own browser keeps both pages).
  The same `payment_busy` comes while the Orbi still has to build the checkout of another purchase at this shop again (path B).
  When the Orbi's own browser would be filled (path B) and the same Orbi made a newer order at this shop, whatever became
  of it, or is building an older one again (this rule, or another address or gift), that checkout took the place of this one: nothing is paid, the order becomes `cancelled`, its card `replaced`, the
  answer is `order_state` 409, and the Orbi is woken to build the checkout again with a new `idemKey`. An order still `approved` when its payment broke off, or after
  10 minutes, becomes `cancelled` (nothing was sent). Answer `{status:"paying", last4}`. The server then reads the checkout total
  (a different total gives `price_changed` and a new pay card before any card data leaves), moves `approved → paying`
  once and fills and submits the checkout once with a pay recipe (`shop/recipes.rs`). Declined: `declined` and a new pay
  card, never retried. 3-D Secure or an unclear page: `unknown`. The pay card ends with its order. A restart cancels
  an order still `approved` (card `failed`) and makes one that was `paying` `unknown`; the Orbi is told in both cases,
  and a shutdown waits up to 80 seconds for a running payment or mail send. No recipe on a Docker computer with the browser on: path B
  (`shop/pay_own.rs`) fills the Orbi's own browser with the Orbi paused, only when the page is on the shop's origin, its
  one total equals the order (else `price_changed` and a new pay card first) and the card fields are found by
  `autocomplete` (with fallbacks); one fill batch on stdin, one click, then the server waits for the page to leave the
  form. A browser on another page of the shop is sent back to `checkoutUrl` once. Left: card fields that still hold a
  value are cleared, the order stays `paying` with `confirmedByUser`, and the Orbi reads the page and reports `paid`. Declined
  words: `declined` and a new pay card. 3-D Secure after the click: the live-screen handoff; "Gerade nicht" there makes
  the order `unknown`, not `cancelled`, because the server has already clicked. Still on the form: the fields
  are cleared (or the page reloaded) before the Orbi runs again, and the order is `unknown`. Unknown fields, a foreign
  payment frame, 3-D Secure or a CAPTCHA before the fill, or no recipe on a local server: the live-screen handoff
  (path A). The Orbi's `paid`, `declined` or `failed` report closes the pay card. Saved card details
  stay encrypted in the vault ([ADR 31 amendment](adr/0031-pay-card-in-chat.md#amendment-2026-12-11-maintainer)).
  For an Orbi the bridge class is `Never`.
- `POST /api/orders/{id}/address` `{addressEntry, makeDefault?} | {address:{name, street, zip, city, country?}, makeDefault?}`: the user picked
  another saved address in the pay card, or typed a new one there ("Neue Adresse"). The Orbi already typed the old
  address into the shop, so the order is cancelled (only from `awaiting_approval`, under the pay card's lock, else
  `order_state` 409) and the pay card shows `readdress`. A typed address is saved as "Lieferadresse" (or "Lieferadresse
  2" …, country `DE` by default). It is for this purchase alone, the default address stays; only `makeDefault: true` (the
  card's switch "Auch für spätere Käufe nehmen") makes it the default. The Orbi is woken to check out again with it and
  a new `idemKey`. The same happens when `PATCH /api/secrets/:id` changes the address an open pay card shows. The same address answers `{unchanged:true}`; an unknown entry `pay_address_gone`,
  a missing field or no address at all `pay_address_invalid`. Answer `{status:"cancelled"}`. For an Orbi the bridge class is `Never`.
- `POST /api/orders/{id}/confirm-paid` ("Ja, wurde bezahlt"): the user says an `unknown` order was paid. It becomes
  `paid` (actor `user` in `order_events`, `confirmedByUser`), the order block and the pay card follow, what was bought
  leaves the cart, and the Orbi is told. It pays and orders nothing. Every other state answers `order_state` 409, also a
  second call; `order_not_found`. For an Orbi the bridge class is `Never`, also in batch approvals and routines. The order
  block of an `unknown` order carries `orderId` and `total` (the approved amount) for the button.
- `POST /api/orders/{id}/cancel` cancels an order before payment starts (`awaiting_approval`, `approved`).
  From `paying` it answers `order_state` 409: the user may have paid already; they answer the handoff card
  ("Gerade nicht"), or after 30 minutes the order becomes `unknown`. For an Orbi the bridge class is `Never`.
  An Orbi reads `GET /api/orders/{id}` and deletes parcels and watches only of its own chat.
- `GET /api/bots/{id}/parcels` lists parcels; `DELETE /api/parcels/{id}` stops tracking (`parcel_not_found`).

### Watches

- `POST /api/orbi/watches` `{url, belowCents? | wantAvailable?, name?, variant?, instruction?}` creates a
  routine with the trigger `{kind:"watch"}` (no schedule) plus a watch (`botctl watch add`). At most 20. The server reads the page every
  6 hours itself (https only; private, loopback and link-local addresses are refused after DNS and the
  checked address is the one used; no redirect to such an address; only the first 2 MB of the page are read; 20 s) and reads the
  schema.org `Offer` from JSON-LD (of a `ProductGroup` the `hasVariant` that fits `variant`, the cheapest one for sale when several fit; offers that differ in size, colour or name and products of one name are narrowed by `variant` the same way; without `variant` the one variant or offer whose own address is the watched one, if exactly one is; of several different articles the one with the page's address or in its title, else none). The price of a sold-out article is never a hit and reaches no limit, also when the watch is created. `belowCents` counts in the currency
  of the shop. What the page says when the watch is created is its first check, so nothing that holds already is a hit; a `belowCents` equal to the price of that moment means "cheaper than now". The chat line that confirms the watch is the server's and names article (the page's product name, else `name`, else the words of the address), shop, today's price and the limit; the command's answer repeats it. A model turn starts only on a hit: once per change, and again when the price within the limit falls further; its data name the `currency`. A page that does not name what the watch waits for
  (the price, or for `wantAvailable` the stock) puts one line into the chat; a page that does not answer is tried again after 15 minutes, and a second failure puts one there too. Errors:
  `watch_invalid`, `watch_limit` (409), `watch_url_refused`, `watch_page_unreadable`, `shop_not_here`.
  The route reads the page once before it creates anything: a 4xx answer (other than 408 and 429), a redirect loop, a
  redirect into a private network or away from https, or a page without
  what the watch waits for is `watch_page_unreadable`; if the page does not answer just then, the watch is
  created and `message` says that nothing was checked yet. A shop's block is never worked around.
- `GET /api/orbi/watches` lists them. `GET /api/bots/{id}/watches` lists them for the app;
  `DELETE /api/watches/{id}` stops one (`watch_not_found`) and pauses its routine; that routine cannot be switched on
  again (`watch_over`, 409).
- A watch is a routine whose `trigger` is `{kind:"watch"}` (ADR 29 D9): the clock never starts it, the watch tick does
  (after the parcel poll, one page at a time, every 6 hours; the model runs only on a hit). `POST /api/routines/{id}/run`
  on a watch only asks the Orbi to look at the page. A watch takes no `cron`, `at` or `trigger` in a `PATCH`
  (`mail_trigger_invalid`); pause it with `enabled:false` or delete it. Watches made before this change are moved to the
  trigger at the next start. In the app the routine list shows "Beobachtet alle 6 Stunden".
- DHL parcels are polled every 2 hours only when the reserved secret `dhl` exists, for 30 days; then the Orbi is told once.
  An order with several parcels shows a `problem` first, else the parcel furthest behind, and is `delivered` when all are.
  The Orbi's `delivered` without `tracking` is refused (`order_invalid`) while more than one parcel is on its way, and `shipped` for a parcel that is there already is refused (`order_state`).

### Places, weather and map

Travel and everyday track of step 7 (W1-TRAVEL). The public services are free and keyless; OrbitBot sends the project's User-Agent `OrbitBot/<version>` (no person, no email) and keeps to one request per second each towards Photon and Nominatim. Weather calls follow a Photon lookup, so they stay at about one per second as well. The environment variable `TRAVEL_UPSTREAM` (tests and the test instance only) replaces all of them with a local fake and is ignored unless it is an `http://` loopback address (with a fake nobody waits for the one-per-second limit). `cargo test --locked live_services -- --ignored` makes one real call to each service.

| Route | What it does |
| --- | --- |
| `GET /api/orbi/place?q=&limit=` | `botctl place search "<words>" [--limit N]`. Photon (photon.komoot.io) search, 1 to 10 places (default 5): `{places: [{name, kind, address, lat, lon, countrycode, osm?, url?, phone?, opening_hours?, cuisine?, features?}]}`. What is known beyond the address comes from a second lookup in OpenStreetMap (Nominatim, by the id in `osm`) and appears only when it is there; `features` are words of a fixed list (`outdoor`, `wheelchair`, `vegetarian`, …). Photon is asked at most once per second; a caller waits up to 5 seconds for its turn (`429 place_busy` after that). Photon may take up to 60 seconds to answer (it needed 35 to 50 seconds on 2026-12-09); the other services get 10 seconds. `502 place_unavailable` when Photon does not answer in time. An empty `q` is `400 query_invalid`. |
| `GET /api/orbi/weather?place=&days=&day=` | `botctl weather "<place>" [--days N] [--day D]`. `day` (0 = today, default; else `400 query_invalid`, at most `days` minus 1) is the day the user asked for: for `day` above 0 the card carries `"focus": day`, so the client leads with and highlights that day. The place is looked up with Photon, then Bright Sky (DWD) answers for places in Germany and Open-Meteo for all others, and also where Bright Sky's current temperature comes from a station more than 300 m above or below the one of the same hour (mountains). `days` is 1 to 10 (default 7, a week: the card shows five and the rest behind "Mehr anzeigen"; else `400 query_invalid`). The answer is the `weather` block card of `POST /api/orbi/show` including `"type": "weather"`, so an Orbi saves it to a file and shows it with `botctl show`. The block names its data in `source` ("Deutscher Wetterdienst" or "Open-Meteo.com"; the card footer shows it; Open-Meteo's free tier is for non-commercial use). Answers are kept for 15 minutes per place and day count (at most 500 are held). `404 place_not_found`, `429 place_busy`, `502 weather_unavailable`. |
| `GET /api/map?lat=&lon=&z=&w=&h=&theme=&lang=&covered=` | Free. The map behind the `places`, `hotels` and `map` cards as an `image/svg+xml` picture of `w` by `h` pixels (64 to 2400) around a point, drawn by the server (`map_render.rs`) in the app's light or dark look (`theme`) with German or English names (`lang`). `z` is 1 to 19, parts of a step are fine (the world is 256 · 2^z pixels wide); anything else is `400 map_out_of_range`. `covered` (`x,y,w,h;…`, at most 80) names the boxes the app puts pins and cards on: no name is written there. The answer may be kept for 7 days (`private`) and carries its own CSP (no scripts). The data are the vector tiles of OpenFreeMap (OpenStreetMap data, OpenMapTiles schema; free, no key, no limit); only the server asks for them, so the user's address stays hidden. Tiles are kept in `DATA_DIR/tiles/z/x/y.pbf` for 7 days and older ones still serve while the service does not answer; the daily tidy keeps the folder under 400 MB (oldest first). `502 map_unavailable` when a tile is missing. Not reachable for Orbis through `botctl app` (class Never). |
| `GET /api/logos/{domain}` | Free. The favicon of a shop, airline or carrier that has no vendored mark (`core/brand-marks.js`, Simple Icons), for the logos in the block cards and the pay card. `domain` is a plain lower-case host name (`thomann.de`), else `400 logo_domain`. The server fetches only `https://{domain}/favicon.ico` itself, never through a third-party favicon service, with the guard of the price watch (https, public addresses only, redirects checked again, at most 64 KB), keeps only ICO, PNG, GIF, JPEG, WebP or AVIF (by their first bytes; never SVG) in `DATA_DIR/logos/` for 30 days and a miss for 1 day, the folder under 20 MB (oldest first), and asks at most 12 new sites at once, then one every 2 seconds. `404 logo_not_found` when there is none; the client then keeps the letter badge. With `?cached=1` (the icon in front of a chat link, `core/markdown.js`, and a card logo taken from the card's own `domain` or `url`, `core/brand-logos.js`) the server answers only from `DATA_DIR/logos/` and never asks the site: a link or a card may come from a page that slipped an Orbi words, and a fetch on display would tell that site the message was read and where the server is; a site with no kept favicon answers `404 logo_not_found` and the link shows a globe, the card its letter badge. Without it the client only asks for the airlines and parcel carriers it lists itself and for the shop of a pay card (the server fills that checkout anyway). Answers `Cache-Control: private, max-age=86400`. Not reachable for Orbis through `botctl app` (class Never). |

The `map` block card is `{type: "map", title?, center?: {lat, lon}, zoom?: 1 to 18, items: [{name, lat, lon, note?}]}` with 1 to 20 items; the client (`core/map-view.js`) puts numbered pins on the picture of `GET /api/map`; a tap opens the large map, which can be dragged and zoomed. Without `center` and `zoom` the client fits the pins. A `hotels` card shows its map like a `places` card, with the price per night on the photo cards and "Buchen" on the page of a hotel.

Besides `name` and `price` a `hotels` item may carry `total`, `was`, `image`, `images` (up to 8), `rating` (of 5), `reviews`, `stars` (0 to 5), `area`, `address`, `distance`, `about`, `room`, `breakfast`, `cancel`, `checkin`, `checkout`, `phone`, `features` (up to 16 known keys or short words), `url` (the offer), `site` (the hotel's own page), `lat` and `lon`, and what the server takes from OpenStreetMap: `kind`, `countrycode`, `osm`, `opening_hours`, `cuisine`; the card itself `guests`. Before the card is stored the server fills what is missing: a hotel is looked up in OpenStreetMap by its name and the town the `title` begins with (`place_details.rs`), and its own page gives up to five photos and the schema.org facts (stars, guest rating, address, phone, check-in, amenities; `hotel_page.rs`). A page counts only when its title or its address, after all redirects, says the hotel's own name; a hotel whose name fits only in part ("Motel One") needs the same door or a point next to it. A rating and its count always come from the same source. What the Orbi wrote stays, a `rating` above 5 is taken as one of 10. A `flights` row may carry `bags`.

A `places` card always shows its map, with a small photo card beside every pin that has room; a tap on one opens the large page of the place (pictures, opening hours, address, phone, website, features). Items: `{name, address, kind?, url?, image?, images? (up to 8), about?, rating?, price?, open?, hours?, opening_hours? (OpenStreetMap syntax), phone?, cuisine?, features?, stars?, countrycode?, lat?, lon?, osm?, table?}`. Before the card is shown the server completes it: what is missing from OpenStreetMap (`place_details.rs`, at most 11 seconds) and up to five pictures from the links in the card, the place's own website, or, for a sight, Wikimedia Commons (`card_images.rs`). The answer's `message` names the places that got no picture. The card's own `day` ("2027-01-02") is set by the server only, from the user's words (`weather::day_from_request`: the next six days, or further ahead when the words name a weekday with its date, "Samstag, 9. Januar", or with "nächste Woche"): until that day the card says "Sa. geöffnet" with its hours, or nothing when they cannot be read, instead of whether the place is open now. `seenAt` (milliseconds) is set by the server as well: an hour after it the card no longer repeats the Orbi's `open`; `opening_hours` still count. "Tisch reservieren" shows a summary and sends the request, "Tisch anfragen" sends it at once.

### Teach, 1Password, memory import

Teach (ADR 29, "Vormachen"). The user shows a task once on the Orbi's live screen; the Orbi turns it into a skill.

| Route | What it does |
| --- | --- |
| `POST /api/bots/{id}/teach` `{on, task}` | With `on: true` (default): opens the Orbi's browser headed on the screen, takes the Orbi's computer for the user (like the takeover) and posts the handoff card "Zeig mir die Aufgabe einmal. Tipp auf „Fertig“, wenn du durch bist." Every 5 seconds (at most 120 samples, 10 minutes) the server reads the page address and a screenshot into `DATA_DIR/recordings/<bot>/<recording>/`, outside what the Orbi's container mounts. `Fertig`, "Zurückgeben" or the end of the time end the takeover and queue one `[teach]` turn for the Orbi: the task and the page addresses (without query and fragment) in the `<untrusted_data_webhook>` wrapper. "Gerade nicht" (also shown on this screen card, card flag `cancel: true`) drops the recording, and a job the lesson had cut off goes on with one event that says the lesson did not happen; a timeout with no page address is treated the same, and its card is closed like after a restart. Ending a lesson queues only the `[teach]` turn, never the generic "Bildschirmübernahme beendet" one, and "Fortsetzen" on the pause pill ends the lesson as "Fertig". After a restart the open lesson card is settled as "Gerade nicht". `on: false` ends the session as "Fertig". `409 teach_needs_screen` on a local computer or with the browser off; `409 recording_active` while one runs. Answer `{ok, recording}`. Bridge class: never. |

Screenshots are deleted after the skill decision (saved or overwrite denied) or after 7 days by the daily tidy. The test stand-ins `ORBITBOT_TEACH_FIXTURE` and `ORBITBOT_ONEPASSWORD_FIXTURE` only work together with `ORBITBOT_TEST_MODE=1`, which only `playwright.config.js` sets. A step recorder (CDP) is not built.

1Password (ADR 29 D13, D14). The `op` program of the server reads a login; the token of a service account lives in the reserved server secret `onepassword`.

| Route | What it does |
| --- | --- |
| `GET /api/onepassword` | `{connected, state, message}`; `state` is `connected`, `no_token`, `no_program` ("Programm 1Password fehlt auf dem Server") or `error`. No titles, no values. |
| `PUT /api/onepassword` `{token}` | Saves the service account token and answers like `GET`. Secrets class: an Orbi cannot use it. |
| `DELETE /api/onepassword` | Forgets the token. |

The Orbi asks with `POST /api/orbi/onepassword/connect` (`botctl onepassword connect`): the connect card for the plugin `1password` (card flag `manual: true`: it only opens the page about service accounts, nothing is polled) and the secure form for the secret `onepassword` (label "Schlüssel des 1Password-Service-Kontos"). A new token is saved over the old one, so a revoked token is replaced from the chat. With a token saved but no `op` the Orbi gets no form, only the line "Programm 1Password fehlt auf dem Server". Every waiting connect card turns "connected" when the check passes. After the user saves, the server checks the status; if `op` is missing the chat gets the line "Programm 1Password fehlt auf dem Server" and the connect card stays open. `botctl browser login <titel> --url <seite>` looks in the OrbitBot vault first, then in 1Password, then shows the secure form. `op` references use the item and vault ids, so titles like "Amazon (privat)" work. If `op` is missing, a `browser login` for a name the vault does not know falls to the secure form and the answer carries `"onepassword":"not_connected"` plus a sentence (no error code). If `op` fails (an expired token, no answer), the form comes too, the chat gets the line "Dort wurde nicht nachgesehen: <reason>" above it and the answer carries `"onepassword":"error"`. Of several items with one title, the one saved for the website of `url` is taken, else the first. With the browser off the login is refused before any card. A 1Password login always posts an approval card (reason `geheimnis`, text "Meldet sich bei <domain> mit deinem Login aus 1Password an."; when the page is not one of the item's websites the text is "Achtung: Der Eintrag „<titel>“ gehört zu <hosts>, die Seite ist aber <domain>. Trotzdem …?"): an "Erlauben" that came after the Orbi stopped waiting pays for exactly one fill; no "Immer erlauben", no rule or word of the user waives it. On the item's own website the login also follows to its subdomains and `www.` (https, usual port); a foreign website the user allowed counts for exactly that one. The values go into a temporary mask set (10 minutes) and into the browser through `agent-browser batch` on stdin only.

Memory import (ADR 29 D15, D22).

| Route | What it does |
| --- | --- |
| `GET /api/memory/import/prompt` | `{prompt}`: the sentence the user sends to the other assistant (own wording, `share/import/gedaechtnis.md`). |
| `POST /api/memory/import/parse` `{text}` | `{lines: [{text, known}], new, known}`: strips fences, headings, bullets and the numbers of a list (not the day of a date); at most 200 lines of 300 characters (`400 import_too_long`); marks lines `USER.md` already has. Writes nothing. |
| `POST /api/memory/import` `{text}` | Appends the new lines as bullets to the shared `USER.md` under its lock (temp file plus rename). Answer `{added, known}`. A value from the vault is masked before it is written. A `USER.md` that cannot be read is a `500` and stays as it is, here and in `parse`. Bridge class: a card ("Gemeinsames Gedächtnis ändern"). |

Orbi routes: `POST /api/orbi/teach` `{task}` (`botctl teach "<task>"`, same as the user route for the calling Orbi), `POST /api/orbi/skills/draft` (`botctl skill draft --json F`; `{name, title?, description, inputs?: [name], steps: [{intent, hint?, check}], recording?}`; without `title` the words of the user's last message that spell the short name are kept as the title; becomes numbered steps with a "Prüf:" line, an existing name needs the overwrite card, then the chat shows the line "Fähigkeit gelernt" and the recording is deleted), `POST /api/orbi/memory/import` `{text}` (`botctl memory import [FILE]`; answers `{added, known, knownLines, message}` and posts the line "Gedächtnis: N neue Einträge"), `GET /api/orbi/memory/import/prompt` (`botctl memory prompt`), `POST /api/orbi/onepassword/connect` (`botctl onepassword connect`).

### Purchase grants

A routine may pay without a card only through a purchase grant and the server-owned pay container
([ADR 30](adr/0030-routines-buy-within-limits.md)). The Orbi asks; only the user's "Erlauben" starts a grant.
The limits live only in the table `purchase_grants`; nothing the model writes can create, widen or use one.

- `POST /api/orbi/grants` `{routineId, perOrderCents, perMonthCents, origin, payment?, address?, days?, currency?, what?}`
  (`botctl grant request`) makes a grant that waits and posts one approval card (reason `geld`, kind
  `grant:<id>`, 15 minutes, no "Immer erlauben", never closed by a user message). `origin` is the shop, `payment` and
  `address` name vault entries (default: the only one; a missing one gives a secure form and
  `status:"entry_missing"`), `days` is 1 to 90 (default 30), `what` is a few words for the card text. The grant is for
  one shop, one card and one address. Asking again while a card waits answers `existing:true`. After "Erlauben" the
  Orbi gets an `[event]`; "Ablehnen" or expiry ends the grant. Only the routine's own Orbi may ask, and not in a group.
  Errors: `grant_invalid` (400, a key that does not exist is refused too), `grant_no_recipe` (409, the shop has no
  reviewed pay recipe: nothing can pay there without a card), `routine_not_found` (404, the routine in the path), `shop_not_here` (403); an unknown or foreign `routineId` in the body is `grant_invalid` (400).
- `GET /api/routines/{id}/grant` answers `{grant, pendingGrant}`. `grant` is the grant that may pay now (`state:
  "active"`, the one `authorize` uses) or `null`; `pendingGrant` is the newest grant that waits for "Erlauben"
  (`state: "pending"`) or `null`. Both are set while a new grant waits beside an active one: the active one keeps
  paying until "Erlauben" ends it, so a waiting request never hides it. Each is `{id, routineId, state:
  pending|active|expired|revoked, perOrderCents, perMonthCents, currency, origins, activeAt, expiresAt,
  usedThisMonthCents, text}`; `text` is the line of an active grant ("Darf kaufen: bis 15,00 € pro Kauf, 45,00 € im
  Monat, bis 09.01.2027"). The routine list of `GET /api/bots/:id/routines` carries the same two fields. Bridge
  class: free.
- `POST /api/routines/{id}/grant` `{perOrderCents, perMonthCents, origin, payment?, address?, days?}` is the user's own
  grant, active at once. `DELETE /api/routines/{id}/grant` revokes every open grant of the routine at once (and closes a
  waiting card; `grant_not_found` 404 when there is none). Both are `Never` for `botctl app`.
- The order of a routine is checked by `authorize` when `POST /api/orbi/orders` makes it. The routine is the one the
  server's run state names (never the request). It pays without a card only if the grant is active, not expired and not
  revoked; the shop is the granted one; address and card are the granted ones; the currency matches; the total is at most
  `perOrderCents`; this routine's orders of the calendar month (Europe/Berlin) in the states `approved`, `paying`,
  `waiting_3ds`, `paid`, `shipped`, `out_for_delivery`, `delivered`, `problem` and `unknown`, plus this total, stay at most
  `perMonthCents`. The shop must also have a pay recipe. Otherwise the user gets the normal
  [pay card](#cart-and-orders), which expires after 15 minutes.
  The check and the first state change run under one lock, and a revoke is checked again right before the click.
  The run must have been started by the clock (`schedule`, `once` or `catch-up` in `routine_runs`); a mail, a webhook call or a
  start by hand (`manual`, which the Orbi can also trigger through the bridge) gets the card (`trigger`). A routine with a
  mail trigger cannot get a grant (`grant_invalid`). Changing a routine's `instruction`, `cron`, `at`, `trigger`,
  `groupId` or `webhook` ends its grant at once; the user gives a new one.
- While the pay container pays an order (`payment_kind: "container"`, states `approved`, `paying`, `waiting_3ds`),
  `POST /api/orbi/orders/{id}/status` answers `order_state` (409) to every report: the server settles it itself.
- On the grant path there is no approval card: the order block says "Wird bezahlt" and the event log names the actor
  `grant:<id>`. The pay container takes the order from `approved` to `paying` (one submit, ever), clicks once and reads the
  page: a confirmation gives `paid` and the line "Gekauft für 12,90 €"; a decline gives `declined`; 3-D Secure, a CAPTCHA or a
  page nobody can read gives `unknown` (never retried; the line "Bitte selbst bezahlen" or "Unklar, ob bezahlt"). If the shop
  shows another total, or nothing was sent yet and something fails, the order becomes `price_changed` or `cancelled` and a
  successor order with the normal card is made (key `<order id>:c`). A restart cancels an order still `approved` and makes
  an order that was `paying` `unknown`.
- The pay container (`orbitbot-pay-<order>`) comes from the instance's sandbox image with no API socket, no mounts, no
  capabilities, 1 GB, the label `orbitbot.pay=<PAY_LABEL>`, and is gone after 10 minutes at most. The server drives it with
  `docker exec -i … agent-browser batch --json --bail`: card number, expiry, CVC and holder travel only on stdin. Recipes
  live in code (`shop/recipes.rs`); tonight only the loopback test shop (`SHOP_TEST_ORIGIN`, started inside the container
  from `SHOP_FAKE_SHOP_FILE`) has one. Without Docker the test mode (`ORBITBOT_TEST_MODE=1`) uses a stand-in that talks to
  the loopback test shop over HTTP; without either, every order asks with a card.
