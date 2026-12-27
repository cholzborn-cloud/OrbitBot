# 16. One approval per request

Date: 2026-12-01 · Status: accepted · Decided by: the maintainer

## Context

After the user wrote "lösche alles aus 1" (delete everything from point 1 of the Orbi's list),
the Orbi showed one deletion card per command: three cards for one order the user had already
given. The quote check only accepted paths written in the user's own words, and each approved
card covered only its own command. The maintainer's words: "mach es allgemein so das er immer nur
höchstens eine anfrage stellt die gleich alles anfragt in einem was er tun will und wenn ich es
eh gesagt hab garnicht verankere das tief ins projekt".

## Decision

- **At most one card per request.** Once the user allows a card in a turn they started, later
  actions with the same reason pass without a card until the user writes again (a direct or
  group message). The `[event]` turn that carries the late decision on a card of that request
  still belongs to it; no other event does. Routines and other
  background turns never inherit it. Money is excluded: every purchase asks on its own. Sending
  keeps its own rule (drafts). A risky Mac GUI action (`mac_ui:`) always asks. "Ask first"
  rules still win.
- **No card when the user already said it.** A full path counts as named by the user's message
  when the Orbi's reply right before that message names it, so "lösche alles aus 1" covers the
  paths the Orbi just listed. The user's words must still ask for that kind of action (for
  example "lösch") and must not be negated. Bare names, `~`, `/` and wildcards never count from
  the reply.
- **The Orbi asks once.** The prompts tell every Orbi to collect all risky steps of a request
  and ask once with one card that lists all of them, or one command that does all of them.
- Both server rules live in `allowed_without_card` (`approval_cards.rs`) and
  `user_said_covers_listed` (`crates/approvals`), so every harness and every path (hook,
  `botctl approve`, `botctl mac run`, plugins) follows them.

## Consequences

- One click covers the rest of the request for that reason, except deleting. Changed in 0.5.15
  (security review): a yes to a deletion holds for what its card showed and nothing else, because a
  card names neither the folder nor a plugin's arguments. Only the very same call after a late yes
  runs on it, once. What the user's own words name (above) still needs no card, and several
  deletions go on one card with `botctl approve --all` ([ADR 34](0034-batch-approvals.md)).
- The whole reply before the user's message counts, not only the point they picked: "alles aus
  1" also covers paths listed under point 3. Narrow this if Orbis start listing paths they were
  not asked to remove.
- Amends [ADR 12](0012-no-always-allow-for-risky-reasons.md): "asks again each time" now means
  each request, not each command. No saved "always allow" rule is added.
- Note (2026-12-03): the command rules also see behind shell keywords (`do`, `then`, `!`, `{`),
  into `ssh host '…'` and into AppleScript on the Mac. Publishing, paying and mailing from the
  command line, forced pushes, `gh repo delete` and `DELETE` requests to a foreign host ask.
  Throwing away uncommitted Git work asks on the Mac and over `ssh`, not in the Orbi's sandbox.
  To keep cards few, a normal `git push`, `gh pr create`, `scp` and `rsync` stay free. Keys and
  clicks through System Events count as GUI actions (`mac_ui:`) and always ask when risky.
- Added 2026-12-03: the text of a first run (`wake`) is never the user's own words, because it
  holds a name an Orbi chose. A plugin send whose recipient the server does not recognise is
  never covered by the user's words: it always becomes a draft.
- Added 2026-12-03 (maintainer: "eigene sachen und so darf er löschen da muss nichts anfragen"):
  with `COMPUTER=docker` deleting files inside the Orbi's own container never asks. `ssh`, the Mac,
  GitHub and services still do, and so do local and SSH computers. A deletion that asks must carry
  the Orbi's reason in plain words (`botctl mac run|push --why`, a `# warum:` line in other shell
  commands). Without it the server refuses the command and makes no card.
- Added 2026-12-07 (step 6 phase 3): a status question ("Stand?") is answered by the server and does not
  count as "the user wrote again". No waiver ends and no approval card closes. The Orbi hears it
  as steering words during a run but never gets a turn for it.
- Added 2026-12-07 (night plan of step 6): the finish reminder (`[Auftrag offen]`) and the wake-up
  after a missing Mac are events of the server, not words of the user. They quote the order like the
  order reminder, and "zur Erinnerung, keine neue Freigabe" applies: they waive no approval card and
  end no waiver. See [ADR 22](0022-auftraege.md).
- Added 2026-12-07 (D20, relayed requests): a turn that works for another Orbi (a delegation,
  `[agent]`, or a group follow-up only another Orbi named) never carries the user's permission for
  private data, and a brief that quotes the user does not change that: the turn decides, not the
  text. `relay.rs` (`relayed_turn`) is the one place that tells; the `unasked` check moved there
  from `allowed_without_card`, behaviour unchanged. Reading is gated too. The gated routes are
  `mac/pull`, `mac/run`, `mac/ui` tool calls, `screen/check`, `secrets/run`, `secrets/totp`,
  `secrets/browser-login`, `plugins/run` (read tools too), `history?chat=` another chat, and the
  automatic Mac fetch of a named file. In a relayed turn such a route does not run. It posts one
  approval card in the worker's own direct chat ("Ava möchte, dass ich `~/Geheim/kontostand.xlsx`
  lese. Erlauben?", reason `system`, `relay: true`, `asker`, never always allowed, origin
  `background`, so it waives no other card) and answers `403 relayed_private`. The text tells the
  Orbi to answer its asker with "Status: blockiert" and "Was fehlt: Freigabe von {user}" and not
  to wait. One card per delegation, action and target; since 2026-12-24 the key is a keyed digest of
  the whole call (see the note at the end), so two commands with the same first 300 characters are two cards. The card shows the
  target up to 300 characters, a longer one as "first 300… (N Zeichen)" with the full text in
  `detail`. If the user allows it, that same action on that target by that worker for that
  delegation passes once (the next call asks again). An approved or denied card never starts a
  turn (a new turn would not be relayed any more and would find every route open): if the
  delegation is still running the allow just waits there for the call, otherwise the worker's
  chat gets one line: nothing has happened yet, and the job to send to that
  Orbi, in the words the user started it with and never the brief one Orbi wrote to the other
  (not "ask the other Orbi again", which only makes the next card). The server does not run
  the allowed call itself: it keeps only a keyed digest of it, not the call, and a new turn for an
  answered delegation would need the whole delegation path again. The allow does not
  carry over to a new delegation: Ava's second request asks again. A denied card is not asked
  again for that delegation. The card is made by one statement: a unique partial index
  (`approvals_one_open_relay`) allows one pending relay card per Orbi and kind, also for two calls
  at the same moment.
  Details: the Mac screen has two actions, `mac_view` (screenshot, `displays`, the look-only driver
  tools) and `mac_operate` (click, type, keys, every other driver tool), one card each for the
  whole delegation; allowing operate covers looking. `botctl screen shot|displays|click|type|key`
  in Mac mode asks `/screen/check` first (it sends its mode), so the screen is gated on the server
  for every action; the sandbox's own x11 screen is never gated. `mac/push` is gated (`mac_push`).
  `history` is gated for the worker's own direct chat (no `chat=` while the turn belongs to no
  group, and `chat=direct`) and for every group except the one the turn belongs to. The gate runs
  after the input was checked (chat name, Mac connected), so a typo or a missing Mac makes no card.
  A call with no running turn at all (a leftover process after the turn) is refused with
  `403 no_running_turn`, never let through. Limit, said plainly: `botctl` is the gate. A process in
  the sandbox that talks to the Mac app's bridge socket itself, without `botctl`, is not stopped by
  this server; the sandbox is the user's own and the bridge socket is the same trust as before D20.
  A turn the user started is not affected. Trade: delegated Mac work (Ava hands "build
  it on the Mac" to a coder) now needs one tap.

- Added 2026-12-07 (slice 2 of the chat plan): steering words the user writes while an Orbi works
  (heard at a tool call) count as the user's own words for the running request, like a new message
  would. Held `say` texts, delegation notes and `textCheck` events are never words of the user and
  waive nothing. A held text is not stored in `messages`, so `reply_before` never reads it. A replaced
  final answer keeps the waiver only if no newer user message exists in that chat.

- Added 2026-12-08: `botctl app GET /bots/{id}/messages` and `GET /groups/{id}/messages` pass the same
  `relay_gate` as `botctl history` (action `history`, same target), so one card covers both.
- Added 2026-12-16: `botctl app GET /pairs/{a}/{b}` (the worker's messages with another Orbi) passes
  `relay_gate` too, action `pair`, target the other Orbi's name ("… meine Nachrichten mit Bea lese").
- Added 2026-12-22: two ways around the gate are closed. A routine runs later as the worker's own
  turn, where every private route is open, so a relayed turn could leave one behind and read the private data
  then. `botctl routine add|update` and the bridged `POST /bots/{id}/routines` and
  `PATCH /routines/{id}` pass `relay_gate` (action `routine`) after the request was checked and before anything
  is written. The target is the name, the start and the whole instruction, so both ways share one card. Pausing,
  deleting, running and changes that change nothing stay free. The connected Brain folder is the user's files:
  `brain/search` and `brain/read` share one card per delegation (`brain_read`, like `mac_view`), each
  `brain/write` has its own (`brain_write`, target path, mode and text). Without a folder the Orbi's own memory
  stays free. The bridged `GET /approvals` is empty in a relayed turn.
- Added 2026-12-22: the same detour through somebody else is closed. A new Orbi greets at once with its job in its
  own prompt, a changed job counts from the next turn on, and a group with `welcome` starts turns of its members; none of
  these is a relayed turn. So these pass `relay_gate` too, on both ways and after the request was checked:
  `botctl orbi add` and the bridged `POST /bots` (action `orbi_create`), `botctl orbi update` and
  `PATCH /bots/{id}` when the name, the job or the program really change (`orbi_change`, also for the Orbi itself),
  `POST /groups` (`group_create`) and `PATCH /groups/{id}` when the name, the members or the instruction change
  (`group_change`). The target holds the whole job or instruction. Look, model and effort stay free. A price watch needs no
  gate: it exists only in the user's own chat.
- Added 2026-12-25: a new skill passes `relay_gate` too (action `skill_create`, target title, name, description and
  whole text), through `botctl skill draft` and the bridged `POST /skills`: its description stands in the system text
  of every Orbi, also in turns that are not relayed. Replacing a skill keeps its own card. The bridged
  `PUT /settings` with `brain` is refused like `POST /brain/pick`: only the user chooses the Brain folder.
- Not gated in a relayed turn: `botctl delegations` and the bridged `GET /delegations` (the worker's own
  rows with the raw brief and reply). Open for the maintainer.

- Added 2026-12-09: money is never waived by the user's words, and a routine buys without a card only within an
  approved purchase grant ([ADR 29](0029-step-7-scope.md), [ADR 30](0030-routines-buy-within-limits.md)).
- Added 2026-12-24: what the user takes out is never covered. A target behind "außer", "bis auf", "nur nicht",
  "behalte", "statt", "Finger weg von", "except", "instead of" or "keep" counts as not named, so does one that
  "soll bleiben" or that the user "braucht … noch", and after such a word (or a "nicht" with a number or a
  path) the list in the Orbi's reply counts for nothing. A written path covers only that place, not a folder
  of the same name elsewhere; a deletion "in" or "aus" a folder does not name the folder itself ("alles in
  ~/x" does); lines the user quotes with `>` are not their words (`crates/approvals/src/said.rs`).
- Added 2026-12-24: an action that asks exactly what an open card already asks, and nobody waits for that card
  any more (a restart, a wait that ran out), waits for that card instead of making a second one. Orders, grants,
  delegations, batches and changes in the app keep their own rules (`asks_the_same`).
- Added 2026-12-25: a yes given to such a card before the Orbi asked again (after a restart) answers exactly
  that question once: the same action by its keyed digest, in the turn that goes on or the one that brings the
  answer, within 5 minutes and before the user writes. The event that would tell the yes is then dropped, so one
  yes runs one action (`take_late_yes`).

## Note 2026-12-16: four cases only

Only money, sending in the user's name, permanent deletion and public publishing make a card by
default (`RiskReason::asks_by_default`, checked in `allowed_without_card`). `geheimnis`, `system`,
`dauerhaft` and `kalender` keep their values for "Erst fragen" rules, which still win everywhere.
Kept on purpose: the 1Password and `mac_ui:` cards, order and grant cards (ADR 30/31), the overwrite
card (`loeschen`) and the foreign-site login card (kind `login`, the phishing guard). Private,
draft, preview, unlisted and staging publishes are not `veroeffentlichen`.

## Note 2026-12-18: no status questions

The server no longer answers "Stand?" itself ([ADR 23](0023-chat-as-messages.md), addendum 2026-12-18). The question is a normal message: it
cuts the running turn, closes open approval cards like any message and the Orbi answers it. The orders it cut off keep
counting as the user's own words, so the work goes on without a second approval.

## Note 2026-12-21: approval modes

[ADR 33](0033-approval-modes.md) gives every Orbi a mode. This ADR describes what the rules let
through; in "Nachfragen" all eight reasons ask, not only the four above, and in "Auto" and
"Alles erlauben" a card can be skipped. Relayed requests ask the same mode decision first.

## Note 2026-12-22: batch cards

[ADR 34](0034-batch-approvals.md) adds a card for several actions. Each of its items covers only its own
action, once; such a card never counts as "already allowed" for its reason.

## Note 2026-12-24: login details on the Mac are private data

`geheimnis` makes no card since 2026-12-16, so `botctl mac run` and `botctl mac pull` read SSH keys, saved logins and
`.env` files on the user's Mac without one. Reading or copying them there is now `privat`, like the keychain
(`crates/approvals/src/private/logins.rs`); only a plain request to read them waives it (see below). Free as before: programs that only
use their login (`ssh -i`, `git push`, `docker compose --env-file .env`, `source .env`), looking at names and sizes, what is public
(`*.pub`, `~/.ssh/config`), and everything on the Orbi's own computer.

## Note 2026-12-24: a yes counts for what the card names

One rule for every card that is taken up again and every yes that is used later: only when the server knows that the
action, its target and its content are the same. In doubt a new card comes. "The same" is a keyed digest of the whole
call (`Db::action_digest`), never its text on the card, which leaves things out and covers login details.

- **Open card** (`asks_the_same`): the digest of the whole action. A step on a screen (`mac ui`, `screen key|type`) is
  never taken up again: what it hits depends on what the screen shows by then. Nor is `mac push`, whose content is
  still on its way.
- **Request of another Orbi** (`relay_gate_for`): folder and command, tool, account and all arguments, secret, variable
  and command, login, page and fields, path and size, the ids behind a name. The question names the folder, the first arguments and the
  command. `mac_view`, `mac_operate` and `brain_read` stay one card for the delegation.
- **Change in the app** (`botctl app`): method, path and body.
- **Batch**: as in [ADR 34](0034-batch-approvals.md); a Mac item counts for the real folder.

The folder on a card is the real one: a link shows where it leads, and the command runs there. The server cannot look
into the Orbi's own container, a link inside the command itself stays as written, and the question for another Orbi's
request names the folder as that Orbi wrote it, because nothing looks at the Mac before the yes. Every text of a card goes through
`on_card`: vault values and login details known by their form are covered, invisible characters are written out.
An allowed reason still counts for more actions with that reason in the same request.

## Note 2026-12-24: what covers nothing

- **A cover hides one value.** `•••` ends where the shell ends a word: at a blank, `;`, `&`, `|`, brackets, `$(`, a backtick or a line end. What
  stands behind it is another command and stays on the card. A password that holds such a character shows its tail for that reason.
  A value of the vault is known as a whole: it is covered when it is the whole text or one quoted word, unless it reads as a
  command that would ask or is handed to `sh -c` or `eval`. Without quotes it may be commands and stays.
- **Login details**: a closed list of plain requests covers reading them (`private/request.rs`): "Zeig mir die .env", "Schau in die .env",
  "Was steht in der .env?", "Kannst du mir die .env zeigen?". Every other sentence that names the file asks with a card.
  A "no" in a later sentence takes it back, unless it is about changing something.
- **A named folder**: when the request names a path, every login file the command reads has to be that file or lie in that
  folder, and the command may name no other path. When that cannot be told (`$`, a subshell, code), the card comes. A
  command on the Mac that says no folder runs in the user's own one, so a bare `.env` there is `~/.env`. A name that is only printed (`echo`) counts for nothing.
- **Sending is not reading.** A command that reads private data and may carry it to another computer (`scp`, `curl -F`, `aws s3 cp`, code that
  talks to the network) is also `nachricht`, with a target nobody can name. No request, quote or earlier card covers it.
- **Login details never leave without a card of their own**, on the Orbi's own computer as well as on the Mac, in a command, a message or a file
  that goes with it (`private/logins/leaving.rs`). The card names the file and the address ("Schickt Zugangsdaten (shop/.env) an …"), never a
  value. "Schick die .env an …" is no approval, and an earlier yes covers nothing. Signing in with one key at its own service
  (`-H "Authorization: Bearer $(…)"`) is no sending.
- **A program on no list counts too** (added 2026-12-25, `private/logins/reaching.rs`). The card used to come only for programs known to send.
  Now the call itself tells: it names another computer (`-h`, `mqtt://…`, `host.tld:port`), is the tool of a service (`gh`, `glab`, `vercel`,
  `wrangler`, `aws`, `gcloud`, `kubectl create secret`), pushes (`git commit -m "$(cat .env)" && git push`), only opens an address with the file in
  it (`git clone`, `open`, `npm view --registry`), or is started by another program (`npx`, `busybox`, `parallel`, `awk`). It asks only when it is handed
  the login file **as a whole** (`$(cat .env)`, `$(env)` once it is loaded, `< .env`, `-f .env`, `\copy … from '.env'`, `json=dict(os.environ)`, `JSON.stringify(process.env)`). One value picked
  out of it (`mysql -h db… -p"$(grep ^DB_PASS= .env …)"`, `process.env.API_KEY`) is signing in and stays free, and so do `source .env && …`,
  `--env-file .env`, `git push`, `ssh -i` and `kubectl … --dry-run`. A database address (`$DATABASE_URL`) holds a password: as data in a `curl`
  it asks, given to `psql` it does not.
- **A key named after its service** (added 2026-12-25, `private/logins/keys.rs`): `curl` or `wget` with `$GITHUB_TOKEN`, `$STRIPE_SECRET_KEY` or another
  name of a fixed list at a host that is not that service asks with the login card. Free stay names nobody knows (`$API_KEY`), hosts at home or
  written as a variable, `github.<company>` (a company's own GitHub, so a stranger with that host name gets no card) and on purpose the keys for
  language models: every compatible server takes `$OPENAI_API_KEY`. A bot token in `setWebhook?url=…` asks, too: everything written to the bot goes there.
  **Still without this card**, because a rule for it would also ask about everyday work or the server cannot see it: one value sent to a wrong
  place by an unlisted program (`psql -h x -c "… $(grep KEY .env)"`); `docker cp .env app:/x` (a container of this computer); a script file
  that was there before; what only running it shows (`base64 -d | sh`, a file name put together); a program that takes its address from its own
  settings (`newman -e .env`, `wrk -s`); an address put together behind a pipe (`env | base64 | xargs -I{} open …{}`); `docker build --build-arg` with a later push; `expect`; `busybox ftpput`. `botctl send` is judged where it sends, with the real
  text and files, so the shell command brings no second card. In `auto` these stay with the reviewer or run; "Vorher fragen bei" for
  `geheimnis` asks wherever the command names the login file.
- **Who wants to be asked said no yes** (added 2026-12-25, `asked.rs`). "Schick a und b an …, beide Freigaben auf einer Sammelkarte": the order named
  the addresses, so the uploads went out without a card. Now a wish like "frag mich vorher", "erst nach meiner Freigabe", "zeig mir vorher", "nicht
  ohne zu fragen" or "wait for my ok" in the running request takes the user's words back as a yes: every action that asks in the mode brings its
  card, also after an earlier card and with "Immer erlauben", and in "Automatisch" no reviewer steps in. The message right before counts too, unless
  the new one is the yes ("Passt, schick ab") or is about something else. "Du musst nicht fragen", "frag mich nach dem Datum" and "frag Mira
  vorher" are no such wish. "Alles erlauben" follows its switch, as with "nicht löschen". The check knows words, not meaning: a wish said in an
  unusual way is missed.
- **An archive holds what was packed** (added 2026-12-25, `private/logins/packed.rs`, `crates/server/src/archive.rs`). A user asked an Orbi to pack a
  folder and send it to an address. That covered the upload, and the `.env` in the zip went along without a card. Now the server reads the list
  of names in a sent archive (zip, tar, and tar inside gzip, bzip2, xz, zstd through the system's programs), told by its first bytes, not its
  name. An archive the same command makes counts as its folder, also through `shutil.make_archive`, `zipfile`, `ditto`, a pipe, a rename or a copy.
  A login file in it brings the login card, whatever the user asked for. When nobody can look (7z, rar, encrypted lists, a broken file, a folder
  outside the work folder, on the Mac) a normal card says "Inhalt nicht geprüft", and the user's words do not cover that one. Limits: 512 MB unpacked,
  50,000 names, 4 seconds; an archive inside an archive is not opened, and a login file under another name is not found in one.
  `scp` and `rsync` still ask nothing by themselves, so an unreadable archive sent that way brings no card.
- **A file sent by code is a message like one sent by `curl`** (added 2026-12-25): `requests.post(…, files=…)`, `fetch` with a body read from a file, and
  `nc host < file` to another computer ask. Code whose address stands in a variable, and `… | nc host`, still do not.
- **What goes out is on the card.** A command that sends, publishes or pays shows its whole text under Details, with what a here-document or
  `-d` holds (`bash::show_command`, on every route). Over 6000 characters the middle is left out and the card says so without a click.
- **A file that goes out is on the card too** (`curl -d @x`, `-F file=@x`, `gh release upload`, `open("x").read()`, a pipe;
  `private/logins/carried.rs`). The server reads it from the Orbi's work folder when the card is made: text up to 256 KB, never through a link,
  secrets covered, over 6000 characters without its middle. Everything else is named openly on the card: "Inhalt aus Datei x, hier nicht
  gezeigt" (on the Mac, outside the work folder, a folder, a picture, a file the same command changes first). A file with login details under
  another name is a card for login details. A batch card takes only text files it can show (ADR 34).
- **The yes counts for the file as it was shown.** Its digest is part of what the card asks about. When it reads differently after the yes, a
  new card with the new content comes and nothing goes out. Between that check and the start of the command stay a few moments, and an
  earlier yes for the same address still covers a later command of the same request.
- **A payment by a connected app** names who gets it, the amount with its currency and what it is for.
- **A click or a key** whose card nobody decides in time expires at once, and the Orbi hears that nothing happened. A yes would do nothing
  any more. A card left by a restart of the server expires at the first tap.
- **A linked folder** (`--cwd`) is judged by its name and by where it leads. A link inside the command itself stays as written.

- Added 2026-12-27: `botctl find`, `find show` and `history --orbi` read other chats and go through `relay_gate`
  (action `history`) in a relayed turn like `botctl history --chat` ([ADR 24](0024-orbis-use-the-app.md)).
