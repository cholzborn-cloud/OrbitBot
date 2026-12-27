# 48. A card stands with the answer it belongs to

Date: 2026-12-27 · Status: draft (waits for the maintainer) · Builds on [ADR 23](0023-chat-as-messages.md) and
[ADR 31](0031-pay-card-in-chat.md)

## Context

Question, approval, order and pay cards did not say which request they belong to. In the chat, text and card of one answer
stood as far apart as two requests. Later cards were put into an older message, so the chat moved above what the user was
reading. After a pay card the server added one more text.

## Decision

- **Every such card keeps the number of its request** (`requestId`). The page marks a block that belongs to the same request
  as the one right above it, and only then sets them close together. Being neighbours is not enough: two requests in a row
  stay apart. In a group the Orbi must be the same too.
- **Status lines have no number**, and cards from before have none. They keep their distance.
- **Nothing grows further up.** Once something stands below a result, another result card comes at the bottom as a new
  message. Only a correction with `--replace` stays in its place.
- **Order and pay card are the whole answer.** `botctl order create --text` puts one sentence above them and no closing text
  follows. A `say` below is refused once, so that a second job in the same request is not lost; problems, files and
  answers to later words of the user always pass.
- **There is no limit on the number of cards** (the maintainer's decision).

## Consequences

- A card the server shows while the Orbi works on something else gets the number of the running request. That changes the
  distance only.
- A second `say --final` still replaces the text of its result in place.
