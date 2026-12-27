# 39. Routines that stay silent, look first and hand on

Date: 2026-12-24 · Status: accepted, extends [ADR 21](0021-group-routines.md) and [ADR 30](0030-routines-buy-within-limits.md) · Decided by: the maintainer (the four features); the details below by the agent that built them, during a night without questions

## Context

A routine that finds nothing wrote "nothing new" into the chat. Mail routines already had a way to be silent: the word
STILL. The maintainer asked for four extensions, each usable alone.

## Decision

### 1. Silent runs

- Every routine takes the way of the mail routines: the whole answer STILL (as the closing text or through
  `botctl say`) goes nowhere, the start line is hidden, and the history keeps the run as `quiet` ("Nichts Neues").
  Mail runs that said STILL are `quiet` now, too; `skipped` is only a missed run.
- `report` says when a routine writes: `always`, `news` or `open` (the Orbi decides). Only the stored choice counts. The
  first version read it from the words of a routine; a "nur wenn" in half a sentence silenced daily reports, so nothing is
  guessed any more. A new routine always has a choice stored, `open` if nobody names one.
- A routine from before has none: it reports as in 0.5.11, with nothing hidden and no line about silence, until somebody
  chooses. Its prompt is not the one of 0.5.11 to the letter: 0.5.12 also tells every routine to do the task anew when an
  earlier run had the same result, and a result written only as the closing text arrives now. The form shows "As before" for it.
- STILL next to a text that says what went wrong is no silence: the text goes out without the word.
- `always` is a promise of the server, not of the model: a run that shows nothing is asked for its result once more. If
  there is still none, the run is an `error` and the chat says so.
- An error, a stop, an open approval, a card and a handoff that still runs are never silent.
- A run by hand keeps its line, which then says "Nichts Neues": whoever pressed the button gets an answer.
- In a group the run is `quiet` when nobody wrote. With `always` the lead has to answer, as for a message of the user.

### 2. A model of its own

- A routine may name a program, a model and a thinking level (`model`); without it the Orbi's model runs, also after the
  user changes that one. In a group the group's model holds, so a group routine has none.
- Such a routine works in a session of its own, kept per routine. The chat's model and session are never written, so a
  change between Claude Code and Codex cannot end the conversation of the chat. A question the user answers and a
  continuation stay in the routine's session. The next turn of the chat gets once what the routine wrote.
- A model is checked against the program's list when it is saved. When it cannot be used at the time of a run (program
  removed, signed out, model gone, limit or credit used up), the same turn runs with the model of the Orbi, as long as
  the run had done nothing yet. At a limit it takes over in the middle, too, and hears how far the run came: waiting for
  that model would hold up the chat. The chat says so once until it works again; the history says it at each run.

### 3. A check script

- A routine with a schedule may have a small shell script (`check`, at most 8 KB). The Orbi writes it and sets it with
  `botctl routine add|update … --check-file FILE`; `botctl routine check <id>` tries it without saving anything. The
  user sees "Looks first whether there is anything new" with the script and the last result, and may switch it off.
- The contract: what the script prints is the news and goes into the run; no output means nothing new. In the file
  `$STATE` it may keep what it saw. That counts only once the run it led to ended well, so news of a failed run comes
  again. Limits: 45 seconds, 16 KB output (then cut), 32 KB memory.
- The look is a queued turn of the Orbi that no chat shows and no model answers. So it runs one at a time with the
  Orbi's other work, after a restart it runs again, and "stop" ends it. Nothing new: the run is `quiet`.
- It runs where the commands of the Orbi run (its container, over SSH, or its locked folder on the Mac), and without the
  Orbi's token for the server. The approval check reads it like a command of the Orbi, when it is saved and before each
  look. Whatever would ask is refused in every approval mode, since nobody is there to answer; `botctl` and access to
  OrbitBot itself, too. A new script ends a purchase grant of the routine. Other Orbis see neither script nor result.
- The output is foreign text: it stands in `<untrusted_data_check>` with the closing tag defused, the run is told that it
  is data, and the chat does not show it.
- A broken script must never look like "nothing new". It runs with `-e` and `pipefail`, and an error text without any
  output counts as a failure; what may fail needs `|| true`. A page that answers with nonsense is still the script's to notice.
- When the script fails, the run starts as if there were none and is told why. Three failures start a run each, after that
  one in 20 hours does, and each skipped run is an `error` in the history. A hit in between gives no new runs: `curl … |
  grep word` without `|| true` ends with 1 whenever it finds nothing, and would else fail anew after every hit. After a week
  without such a run, or with another script, the count starts again.
- After three failures in a row the chat says that the script fails, at most once a week for a routine, and only after that
  once that it works again, also when a new script repaired it. Another script counts anew.
- The failure is told once and by the server, with the reason in plain words where the end of the script gives one. The run
  that looks instead does the task: it gets what the script kept last, writes news as always, and with nothing new or a page
  that is gone it answers STILL. A text that only tells of the page or the script is left out, too, unless the task asks for
  just that ("tell me when my shop is down"), the text holds anything else, or the user started the run by hand.
- Exit 1 without a word stays a failure: scripts report a real fault the same way. The line in the chat says that it may
  simply mean "nothing found"; the Orbi hears how to correct the script, in the run and at `botctl routine check`.
- It starts no model, no push and no session on another computer: a command of the Orbi may do that without a card, but this
  runs again and again with nobody watching.
- A one-time routine has no script: a silent look would end it without a word.
- A webhook brings its news along and skips the look. A run by hand always runs. `always` and a script exclude each other.
- Known limit: like for every command, the approval check reads the script and not the files it calls.

### 4. Handing on

- A routine may name up to three Orbis (`next`, each with a job) that work on with its result, one after the other. Each
  step is a delegation of [ADR 14](0014-durable-delegations.md) with its own turn, session, deadline and approval rules. Only its
  answer goes forward: to the next Orbi, and from the last one as a message into its own chat. The routine's own result
  stays in the chat of its Orbi, with the usual handoff line under it.
- Loops cannot happen: the list is fixed and short, nobody follows itself, and a step counts as deep as it stands in the
  chain, so its own asks end at the same limits as before.
- The result is all the Orbi wrote to the user in the run, over all its turns and in its order: texts, what a card shows, the
  files. A short announcement stays behind, and so does a last "Fertig." after the result. If there is only that word, the
  next Orbi reads that there is no content; its job says to make nothing up and to say what is missing.
- STILL ends the chain, at the start or in the middle, without a message. If the routine had to ask another Orbi first,
  the chain starts with the turn that has the answer.
- The history keeps the run as `queued` with who works on it, so the clock starts no second one. An error, a deadline that
  passed or an Orbi that is gone or paused end it as `error`, with a line in the chat of the routine (once for the same reason); the last result that nobody
  has seen yet goes into the chat of the Orbi that made it. Stopping the working Orbi or the routine's Orbi, or deleting
  the routine, ends it as `stopped`.
- The key of a step is the run and its place, so a restart goes on where the chain was and does no step twice.
- Group routines have no chain: a group hands work around by itself.
- A step gets no rights with the result: it is data, a purchase limit of the routine does not reach it, and what needs a
  card there asks in the chat of that Orbi.

## Consequences

- Old routines keep working without a change, also in what the user sees: silence and the promise to write come with a choice.
- What an Orbi changes through the app bridge ends a purchase limit like its own command: name, model, next Orbi, task,
  schedule. The user allows it again.

## Note 2026-12-27

Check scripts are what lets an Orbi watch for something new cheaply; `routinen.md` now tells it to set one up on its
own when it should keep an eye on mail, a page or a delivery ([ADR 40](0040-nudges-instead-of-check-ins.md)).
