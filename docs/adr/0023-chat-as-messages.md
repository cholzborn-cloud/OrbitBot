# 23. Chat as messages

Date: 2026-12-07 · Status: accepted · Decided by: the maintainer (chat revision, decisions D1 to D22 of the
chat plan)

## Context

Progress, handoffs and results showed up as cards in the chat. The live card of an Auftrag
([ADR 22](0022-auftraege.md)) was heavy, hid the words of the Orbi, and a handoff showed the raw
brief to the user. The sidebar preview even showed the brief and the reply text.

## Decision

- Progress, handoffs and results are messages. Cards stay only for decisions the user must make
  ([ADR 16](0016-one-approval-per-request.md), [ADR 18](0018-one-card-for-every-question.md)).
- **This replaces the line of ADR 22** "One live card per Auftrag ... one compact card for a plain
  handoff, and a short report". The chat shows no mission card. The Auftrag data, the `mission` event
  and the Mac notice stay.
- **The handoff line is the existing `sent` row** of the asker's chat. Its state is read from the
  delegation (`asked`, `working`, `replied`, `quiet`, `failed`, `stopped`, `expired`). It adds no write
  at a state change, so "exactly once" of [ADR 14](0014-durable-delegations.md) holds. The server
  sends the row again over the existing `message` event at every state change; there is no new event.
- Messages carry `delegation_id` (a new nullable column). The `sent`, `peer` and `reply` rows of a
  delegation are linked to it; old rows are linked once by the migration `handoff_links`, and rows it
  cannot match stay unlinked (shown without text). Nothing is deleted.
- Handoff text is never `role='bot'` and never widens an approval. A reply of an Orbi to a handoff
  does not waive a card.
- The user sees a cleaned brief and reply (no frame, no file list), made in Rust. The sidebar preview
  of a `peer` or `reply` row shows only "Auftrag von X" or "Antwort von X".
- Column names for later steps: not `messages.status` (the queue uses it) and not
  `group_messages.kind` (non-null means "not part of the discussion"). Use `outcome` and `msg_kind`.

## Consequences

- A user who saw a mission card loses it; the report was already a bubble right above it.
- Each state change sends two rows again. That is small.
- Groups, the cap of interim messages and `--final` come in a later slice.

## Addendum (2026-12-07, slice 2: answer budget)

- **Cap.** A request (the key of `order_of`: root of a group, `continues`, follow-up) may post at most
  four interim `say` messages (announcement plus three interims since 0.5.16; before that two) in a direct chat. It applies to requests from the user, routines and
  check-ins and to their continuations. `[agent]` turns and groups are not capped. This is a backstop on
  the server; the prompt asks for an interim only when there is something new.
- **Held texts.** A held text is stored in the new table `held_says`, never in `messages`. It stays out
  of previews, `botctl history`, search and `reply_before` ([ADR 16](0016-one-approval-per-request.md)).
  The Orbi gets a 200 answer "Nicht gesendet: ..." so it does not retry. At the end of the request, if
  no final answer was posted, the last held text is posted as the final answer.
- **`--final`.** `botctl say --final` marks the result and is never held. A second `--final` replaces
  the first bubble (same id) only when the running turn wrote that bubble itself, when the server asked
  for the correction (the quiet text check or a mission's finish check), or when it says the same thing
  again. A final of a later turn (another Orbi's answer, an `[event]`, a continuation) with other
  content is a new bubble, so a result the user may not have read never vanishes (amended
  2026-12-22). A `show --replace` follows the same rule. A replace is also allowed only while no
  newer user message exists in that chat, so a waiver cannot cover text the user never saw.
- **Free checks, no judge call.** Narration (very short, repeated or announce-only texts) is held; texts
  with failure words never are. A final that ends in open work or has more than 600 characters and no
  heading is refused once with a clear code; a repeat goes through.
- **New nullable columns** `messages.request_id`, `msg_kind` (`interim`, `final`), `corrected_at`,
  `heard_at`, `wait_reason`. Names avoid `status` and `kind`. Old rows have `msg_kind` NULL and never
  count toward the cap. Nothing is deleted.
- **Check images.** A screenshot the Orbi takes to check its own work is recorded by SHA-1 in
  `check_images` and is not attached to the chat. `botctl say --show --file ...` posts it when it is
  the result. A text that comes with nothing but such a picture is refused as a whole (`check_image_only`, 2026-12-30):
  posted without it, the same words came a second time with the picture.

## Addendum (2026-12-07, review fixes of slices 2 and 3)

- `botctl` sends `X-Botctl-Features: final` with every call. A `botctl` from an older sandbox image sends no header: the server then posts its `say` as before (no gate), and its turns carry the line that `--final` is unknown. Containers are rebuilt when the image id changes (`sandbox.rs ensure_container`), and `install-server.sh` rebuilds `orbitbot-sandbox:latest` with the new `botctl`, so a deploy brings the new one on the next run.
- A refused `--final` is kept (`held_says`, reason `refused`) and posted at the end of the request if nothing better follows. Texts with failure words pass the interim cap. After a stop or pause held texts are closed without a bubble; after an error or timeout the last one is posted before the error line; after a restart only recent ones are posted.
- A replace is guarded inside the `UPDATE` (no newer message of the user, a card answer counts); if it changes no row the text becomes a new bubble.
- Heard words count as answered only when a bubble followed; otherwise one quiet text check asks the Orbi to answer.
- A joined correction that no tool call picked up gets one short follow-up turn; its line says "wird weitergegeben", "weitergegeben" or "nicht mehr angekommen".
- The Mac is fetched from automatically only in a turn of the user, only from a code span or `file://` link, never from hidden folders, `Library` or keychains.

## Addendum (2026-12-07, live check on the VPS)

- Asking several Orbis at once: `botctl ask --no-wait` returns the open delegation at once (`POST /ask` with `wait: false`). `uebergaben.md` tells an Orbi to send every ask but the last with it, so all Orbis start together. Before, the second ask went out only after the first ask's 90 second wait.
- An approval card of the asked Orbi stays in its own chat, but the asker's handoff line says "wartet auf deine Freigabe" and links that chat (`HandoffView.approval`). Before, the line said only "wartet" while the job could not go on.
- A `--final` is refused once while an Orbi this request asked still works (`answer_waits_for_handoff`): the server knows it from the open delegations, no word list needed. Sent again, it goes through. Before, "Research arbeitet noch" went out as the final answer and the real summary as an interim.
- The closing text of a turn (no `say`) is posted as an interim, not as the final answer, while a handoff or continuation of its request is still open. `[task done]` tells the Orbi to send the result with `--final` once all answers are in.

- Added 2026-12-09 ([ADR 29](0029-step-7-scope.md), D1): an Orbi `--final` message may carry one result block, stored as
  `messages.card = {kind:"block", v:1, type, ...}` (products, flights, hotels, weather, places, map, table, grid, calendar),
  drawn under the text bubble. It is still one message per final and no streaming. The server-only types `cart` and `order`
  answer `403 card_kind_reserved` for an Orbi. The status line is not a card: it is `{kind:"line", icon, title, text}`
  drawn by the existing system line.

## Addendum (2026-12-16, sentences about handoffs)

The maintainer wants the Orbi to tell the chat in a short sentence what it wrote to another Orbi and what it got
back. The server still posts no handoff text as `role='bot'`; the Orbi writes the sentence itself:

- The asker's `--say` says in one or two sentences what it asked for (not the brief word for word).
- On `[task done]` the asker's first sentence says what the other Orbi answered.
- The asked Orbi writes one sentence in its own chat with `botctl say --here` (`POST /say` `here: true`), its
  own words about what it was asked. Only this sentence leaves the delegation turn; every other `say` there
  is still the answer. Outside a delegation turn `--here` is a plain `say`.
- Review fixes (2026-12-16): the sentence is posted once per delegation, not per turn. It is stored as a `bot`
  row with `msg_kind = 'here'` and the delegation's `delegation_id`, and the server looks for that row before
  it posts, so the follow-up turn of a correction, a turn resumed after a restart or a second call post
  nothing (`200`, "Nicht gesendet: …"). `--here` never goes with files or `--final` (`400`). The 300
  character limit holds only in a delegation turn. The sentence never counts for an approval: `reply_before`
  ([ADR 16](0016-one-approval-per-request.md)) skips it, so "ja, lösch die Datei" after "@Toni bittet mich,
  ~/Downloads/alt.dmg zu löschen." still shows a card. It carries no `handoff` line of its own.

## Addendum (2026-12-16, the pair page)

The handoff line no longer opens in place. A click opens the pair page `#pair=<a>,<b>` (`pair.js`): every
message the two Orbis ever wrote to each other (`GET /api/pairs/:a/:b`, the cleaned brief, corrections and
answer of each delegation in both directions), laid out like a chat with the header "A ⇄ B" and the button
"Chat schließen". The files the asked Orbi showed are the chat's file cards under its answer; a waiting job
keeps the link to the approval card. A line to several Orbis opens a menu with one conversation per Orbi.
Group routing lines still open in place.

## Addendum (2026-12-18, bubbles and cards only, direct steer)

Maintainer's order: "im chat gibt es nur karten oder chatblasen", "nachrichten machen immer nen direkten steer",
"alle fertigen nachrichten weg".

- The chat shows bubbles and cards, nothing else. Status, routine and handoff lines are small cards with an icon, a
  title and at most one fact. A quote and, in a group, the name stand inside the bubble. The marks "gehört" and
  "wartet" are gone. One chip per day replaces the time lines; the time of a message is in its menu ("Info"). The
  live line is drawn as the bubble it becomes.
  Changed the same day after the maintainer's first test: the live line, the day and the quiet status, routine and
  handoff lines are plain text without a bubble, and in a group the Orbi and its name stand above the bubble; only
  notices with a button stay cards.
- A paused Orbi shows a small button above the input bar ("Fortsetzen"), no card, and no live line. A quote
  is one line.
- The input bar holds what goes out with the message: files and the reply stand inside it, and it grows upwards. Text
  that reaches the model picker takes the whole width above the buttons.
- Cards say what they are for and what to do. Description lines are gone; what is needed to check a step (kind of
  step, reason, command, a program's own error) is folded into "Details". Amount, shop, domain, recipient and the new-shop
  warning stay on the pay card and the draft.
- A message while the Orbi works cuts the running turn and is answered at once (see [architecture](../architecture.md)). Nothing
  waits for a tool call any more. This replaces the delivery at tool calls and the wait reasons.
- The server writes no text in the Orbi's name: no answer to "Stand?", no "dein Mac macht gerade eine große Aufgabe", no "Okay, ich hab
  gestoppt". Errors, a usage limit and an ended purchase limit are cards.
