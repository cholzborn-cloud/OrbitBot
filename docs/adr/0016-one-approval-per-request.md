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

- One click covers the rest of the request for that reason. An Orbi could add a deletion the
  user did not see in the card; the next user message ends that.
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
  to wait. One card per delegation, action and target; the target key is the SHA-1 of the whole
  target, so two commands with the same first 300 characters are two cards. The card shows the
  target up to 300 characters, a longer one as "first 300… (N Zeichen)" with the full text in
  `detail`. If the user allows it, that same action on that target by that worker for that
  delegation passes once (the next call asks again). An approved or denied card never starts a
  turn (a new turn would not be relayed any more and would find every route open): if the
  delegation is still running the allow just waits there for the call, otherwise the worker's
  chat gets one line ("Erlaubt. Sag Ava, die Bitte darf noch einmal kommen."). The allow does not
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
- Not gated in a relayed turn: `botctl delegations` and the bridged `GET /delegations` (the worker's own
  rows with the raw brief and reply). Open for the maintainer.

- Added 2026-12-09: money is never waived by the user's words, and a routine buys without a card only within an
  approved purchase grant ([ADR 29](0029-step-7-scope.md), [ADR 30](0030-routines-buy-within-limits.md)).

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
