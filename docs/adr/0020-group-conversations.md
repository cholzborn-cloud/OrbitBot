# 20. Group conversations

Date: 2026-12-02 · Status: accepted · Decided by: the maintainer ("mach das gruppen feature wirklich gut mit modell wahl komplett unabhängig von normalen chats … wenn man keinen erwähnt alle gleichzeitig antworten und wirklich direkt miteinander reden")

## Context

A plain group message went round the members until one answered. Orbis never saw a reason to
answer each other, and a group turn ran in the Orbi's direct session with its direct model.

## Decision

- A message without `@` and without a reply goes to every member at once. Group turns do not wait
  for `MAX_CONCURRENT_RUNS`. A mention or a reply goes only to the Orbis it names.
- When the first answers are there, the members react one after the other, each with everything it
  has not read yet, at most `MAX_REACTIONS` (2) times each. The first version let them react at the
  same time: in a live test two Orbis kept swapping opinions and never agreed. In a conversation the
  user started with a mention, only Orbis named with `@` get a turn, and the one that named
  them when their answer is there.
- Orbis named with `@` come before reactions and work at the same time, so parts of a job run in
  parallel. `MAX_CHAIN` (24) turns in a row or
  `MAX_TURNS` (48) in all end everything. The first addressed member of a message
  to several Orbis or to everyone is the lead: it hands out the parts with `@` and, once work was
  passed on and nobody has anything left, gets one turn to sum up.
- A group made in the app starts with introductions (maintainer, 2026-12-03): one short sentence per
  member, then two or three questions of the lead. It is background work like a routine's discussion
  (ADR 21), has no follow-up turns, and the message behind it is never shown.
- Files an Orbi shows in the group reach the others with their next turn.
- After a restart an interrupted group turn is one line in the group. An interrupted `[task done]`
  turn runs again with a warning not to repeat anything, because it alone brings the answer.
- It also ends when all are silent, when the user
  writes something new, or when a member is stopped. A paused member does not hold up the others.
- A group has one program, model and effort for all its members, chosen with the same button as in a
  direct chat (maintainer, 2026-12-02: "modelwahl gilt immer für alle keine einzelwahl einfach 1:1
  wie chat"). A new group copies its first member's once; after that neither side changes the other.
  Every member has its own harness session per group.
- A follow-up turn carries the user's words only if the user addressed that Orbi. An Orbi that
  only another Orbi named has no request of the user, so nothing waives its approval cards.
- A group can have an instruction (at most 4000 characters). Every `[group]` prompt carries it. It
  is never part of the turn's message text, so it waives no approval card.
- The live lines name the lead ("koordiniert") and the members whose turn is queued ("wartet", or
  "pausiert"). Both come from the stored turns (`lead`, `waiting` of the Group).
- A usage limit or an error in a group turn is one line in the group; it does not hold the Orbi.
- A late answer (`[task done]`) posted into the group lets the round look again (2026-12-22), so an
  `@` in it wakes the member. It can also cause one normal reaction or summary turn.

## Consequences

- One plain message costs at least one turn per member and, after the first answers, one more each.
- An Orbi still does one thing at a time: if it works in its direct chat, its group answer follows
  after that. Up to six sandboxes can run at once.
- Credentials of a program go to every Orbi that uses it in a direct chat or in a group.
- Changed 2026-12-03 (maintainer: "wenn einer nicht zuständig ist dann einfach nicht antworten", "mindestens
  einer antwortet"): a message to all still wakes every member, but only those in charge answer. Who stayed
  silent gets no reaction turn unless an `@` names it. If nobody wrote anything, the lead gets one turn in
  which it must answer. Routines may end in silence.
- Changed 2026-12-03 (maintainer: chats "trennen", access on demand): a group turn sees neither the task note
  nor the work log of `MEMORY.md`, and `botctl history` reads the chat of the turn. `--chat` reaches the others.
  Before its first `botctl say` on a message to all, a member gets `409 job_check` once with all jobs, unless the
  message asks everyone. The word `STILL` as an answer is never shown.
- Changed 2026-12-23 (test with real Orbis): "Orbi: nenn drei Orte. Milo: sag danach …" went to everyone, the
  job question made Orbi drop its finished answer, and nobody saw it. A name that opens a sentence with a colon
  or a comma after it now counts like `@Name`. Members called together keep the reaction turns of a message to
  all; one that waited for another gets one `due` turn. What the job question holds back is kept until the
  member writes something, so it cannot vanish when nobody else answers.
- Changed 2026-12-25 (three small models, five messages in ten seconds): the job question is gone. It made
  small models drop finished answers that nobody else gave. Now a finished answer is shown. `409 job_check`
  comes once, and only for a text that repeats what another member just answered to the same message; sent
  again it goes out. Before that a member waits up to 20 seconds for one that was woken earlier and is still
  writing. What an answer to several messages does not touch, the round collects afterwards, once: "each of
  you" from every member still missing, the rest by one member. Work shared out by name ("Zora macht den
  Ablauf, Pino die Einkaufsliste") counts like calling each of them. After a stop the next turns are told what
  was stopped and not to go on with it. A second final text of a turn that says something else is a second
  bubble. The price is an occasional double answer to a small question.
- Added 2026-12-07 (step 6 phase 3): a recognised status question in a group is answered by the server
  (`kind` `status_ask` and `status_answer`). It does not end the discussion, wakes nobody and starts no
  round; running work goes on. Orbis do not see these messages in their prompt or history.
- Added 2026-12-07 (night plan of step 6): when a round goes quiet and the group has an open mission
  with a plan whose gate is not empty, its owner gets one `finish` turn with what is missing (the
  `[Auftrag offen]` reminder). It follows the cap of the direct chat (at most 2, the second only
  after step progress; none while the next open step is the user's), `MAX_CHAIN` and `MAX_TURNS` still end everything, and it is no message of
  the user, so it waives no approval. The one-time `close` turn stays. "Lead decides first" and
  step-driven member turns were dropped: `@Name` already wakes members. See [ADR 22](0022-auftraege.md).
- Added 2026-12-07 (chat plan, D15: groups speak with one voice). Superseded by the changes of
  2026-12-08 below (chat plan D29 and D31): every member posts visible bubbles, at most two
  in-between texts each, `member` rows are no longer written, and the voice only sums up.
  What the Orbis do stays as it is: a message without `@` still goes to every member at once,
  and the members still read each other's texts ("alle gleichzeitig antworten … direkt miteinander reden" stays true for them). Only what the
  user sees is folded. A message of the user is a request (its id). The first member that speaks is
  the voice (maintainer rule: the sensible default, no extra routing turn); with exactly one named
  member that member is the voice from the start. The claim is one atomic update on the new table
  `group_requests`, so two members that start together never both get it. The voice's texts are
  bubbles under the cap of the direct chat (at most three in-between texts, a final never held,
  counted per request and only for the voice). Every other member's text is stored in
  `group_messages` with `msg_kind = 'member'`; the `kind` column stays empty, because a non-empty
  `kind` drops a row from `group_dialogue`, the rounds and `job_check`. The user sees one routing
  line (`kind = 'route'`, updated in place) that opens to those texts. "the lead … gets one turn to
  sum up" now means the voice. "If nobody wrote anything, the lead gets one turn in which it must
  answer" is unchanged. Introductions and routine discussions keep their bubbles. A handoff that an
  Orbi starts in a group turn writes its note into `group_messages` (`kind = 'handoff'`) inside the
  transaction of `create_delegation` instead of a `sent` row in the direct chat ([ADR 14](0014-durable-delegations.md)): a
  retry or a join writes it once. Handoff, route and member rows are not unread. Nothing old is moved
  or deleted; past group handoffs stay as `sent` rows in direct chats.
- Changed 2026-12-08 (maintainer: "sieht noch sehr unübersichtlich aus, an manchen Stellen gehen Teile verloren
  in den eingeklappten Bereichen", "viel weniger Anhänge"): a group speaks with the lead's voice. Members report
  to the lead, not to the user; one relay line shows who does what and opens to their messages. The lead's final
  answer carries every member's result, so no result is ever folded, and a later message never moves into an
  older fold. Details: step 6 chat plan, section 10.
- Changed 2026-12-08 (maintainer: "im Chat nur Nachrichten, die erklären", ".md nur auf Anfrage"): no member and no lead
  posts a file to the group unless the user's request asks for one. Files stay on the Orbi's computer; prompts and
  commands go into the message as copyable code blocks.
- Changed 2026-12-08 (later the same day): members speak in the group again and talk to each other directly with mentions; the lead opens with who does what and closes with one summary; one live line under the last message names all working Orbis and cannot be opened (step-6 chat plan, section 11).
- Changed 2026-12-25: if the lead stays silent in the turn in which it must answer, one more member gets that turn, then
  the group tells the user that it has no answer. The voice may stay silent instead of summing up when the whole result
  already stands in one message.
- Changed 2026-12-30: a question that needs one answer gets one. The `409 job_check` of 2026-12-25 came only for a text that
  shared words with the question or repeated the first answer. Short questions have no such words ("wie lang geht der",
  "welchn soll ich nehmen"), so both members that started together answered, once with different verdicts. Now every
  finished answer after the first is held back once, whatever it says. The member sends it again only if the first
  answer is wrong, answers something else or waits for it; another taste is no reason. Looking and posting is one step per group,
  so two that finish at the same moment do not both go out. The first answer goes out as fast as before. "Jeder von euch",
  "seid uneinig" and "einer dafür, einer dagegen" are not held back at all. An answer that merely mentions the member whose text it
  held back does not wake that member. The member decides, not the server, so a second answer stays possible.
- Changed 2026-12-30: question cards ([ADR 18](0018-one-card-for-every-question.md)) stand in the group. Before, the server refused
  them there and the Orbi asked in its text, which woke the whole group again. A card is a row of the group with the question as
  its text, so history, previews and search read it. A tapped answer is no new message: it joins the card, and the asker goes on
  in the same discussion, so work of others and the summary at the end stay in place. While a card waits only an `@` wakes
  a member. A typed message to nobody in particular goes to the members whose cards wait; one to another member leaves the card
  open. After a stop of the group a card still takes a tap, but the next typed message is for all again. The same words are
  never asked twice; whether other words mean the same the second member decides, once, like for answers. An answer waives no
  approval.
