# 46. Each Orbi keeps to its job, the main Orbi coordinates

Date: 2026-12-27 · Status: draft (waits for the maintainer) · Builds on [ADR 14](0014-durable-delegations.md)

## Context

Every Orbi did whatever it was asked. Jobs were only a description, so work ended up with the wrong Orbi and its memory.
The maintainer wants the main Orbi to coordinate and the others to say "give that to …" when a job is not theirs.

## Decision

- **The server decides whether duties apply**, not the model. `prompt::duty` writes one line into the prompt of a direct
  chat. It stays empty without a main Orbi, for an Orbi without a job, when no other Orbi has a job (for the main Orbi)
  and in groups.
- **The main Orbi** hands on what clearly belongs to another Orbi's job, brings the results together and answers itself.
  Small things, jobs nobody else has and what the user explicitly wants from it, it does itself.
- **Another Orbi** does not do a job that is clearly not its own and more than a trifle. It names the right Orbi, else the
  main one, and asks with one question card: pass it on, or do it yourself. Short questions, side steps of its own work,
  its routines and reminders, and every case of doubt stay with it.
- **The click uses what exists**: the question card ([ADR 18](0018-one-card-for-every-question.md)) and `botctl ask`. The
  result comes into the chat where the user asked.
- **No loops.** A job that came from another Orbi goes back once, with one sentence, and is never passed on from there. If
  it comes a second time, or the user wants it from this Orbi, it is done.

## Consequences

- Passing on costs one short turn of the Orbi that was asked first.
- For the Orbi that takes over, the job comes from an Orbi. Private data can therefore need an approval, also when the user
  clicked. Nothing was loosened for it.
- There is no switch. Without jobs, or without a main Orbi, everything is as before.
- The rule is prompt text. Whether models refuse at the right moments has not been tried with a real one yet.

## Open decision

Should the result come into the chat where the user asked (as built) or into the chat of the Orbi that did it?
