# 40. Nudges with an occasion instead of a check-in every two hours

Date: 2026-12-24 · Status: accepted · Decided by: the maintainer

## Context

"Proaktiv" woke the primary Orbi every two hours from 08:00 to 20:00, seven times a day. Most runs found nothing:
they cost usage and now and then produced a message nobody needed. The maintainer wants no fixed two hours, but a
sensible follow-up, only when something needs it, and about everything, not only mail and calendar.

## Decision

1. **The server looks, not a model.** `nudge.rs` reads the server's own database every five minutes. Without an
   occasion no run starts.
2. **Occasions** are things the server really knows: open questions, hand-offs, drafts and approvals; a last
   question without an answer (not a polite closing one, and only in the primary Orbi's own chat); questions in groups; missions and task notes that stand still; a turn that ended with an error; a
   routine that keeps failing; a purchase limit that ends; orders and parcels that are unclear, late, stuck or just
   arrived; mails a mail routine skipped; and tomorrow's entries of the newest calendar card. Flight and hotel
   cards are search results, not bookings, so travel days come from the calendar.
3. **Connected apps** (calendar, mail, tasks, messages) are looked at by the Orbi, once in the morning and once in
   the afternoon at most, and only where reading needs no card. The server does not read them itself: it would
   need a reader per service, and mail already has one ([ADR 29](0029-step-7-scope.md)).
4. **The Orbi decides.** One run gets up to six occasions and writes one short message, or answers STILL.
5. **Never twice.** The key of an occasion holds its state, so it returns only after a change. It counts as told
   when the run ended well or the Orbi said something; a run that failed or was cut off returns. What a check-in
   asked itself is no occasion. Skipped mails are known by the newest of them, a failing routine by the last run
   that worked.
6. **Limits:** 08:00 to 21:00 server time, two hours apart, four runs a day (silent ones count), not within 30
   minutes of a message of the user in any chat and not while the Orbi works, is paused or at its usage limit. The
   hours, the switch and the age are checked again right before a run starts: one that waited for more than an hour,
   into the night or over a restart ends without a word. A usage limit ends it, too: no line in the chat and nothing
   that goes on later.
7. **Asking, not acting, by a positive list.** In such a turn an Orbi may look, write to the user, keep its own note,
   ask another Orbi and note a one-time reminder. Everything else is refused in every approval mode, also what is
   new and not on the list yet. Two places decide: `nudge::may` for every way to the server (`botctl`, the app
   bridge, the Mac) and `approvals::tool_only_looks` in the approval hook for the program's own tools, its shell and
   mounted MCP tools. A refusal makes no card. Words of mails, appointments and cards are data. Of another Orbi's chat
   the primary Orbi hears only that something waits there, not what.
8. **The mark travels.** It is stored (`delegations.nudge`, `routines.nudge`, the card of a continuation), so the job
   of another Orbi, its answer and the run of a noted reminder may no more than the check-in, also after a restart.
   A turn the server queues by itself names the turn it goes on with, and `Db::in_nudge` follows that link: no caller
   has to pass the mark on. The server never tells an Orbi to finish its work after a check-in.
   The user's own words lift it: their turn has the normal mode, and so has a reminder they change.
   What they write during a check-in gets a turn of its own.
9. **Follow-ups the Orbi notices** are one-time routines (`botctl routine add --at`). They existed already; only the
   prompt names deadlines now. In a check-in they are due between 08:00 and 21:00.
10. **The switch stays** with its old setting: on by default, off stays off. `GET /api/checkin` loses the read-only
   `cron`.

## Consequences

- A quiet day costs nothing, a full one at most four runs instead of seven.
- With a calendar or mail app connected there are up to two runs a day even when they find nothing. The server
  cannot know that before.
- The small shell reader of `tool_only_looks` knows plain commands only. In a check-in it refuses harmless ones, too
  (`python3`, `curl`, writing a file of its own); the Orbi then offers the work instead.
- The hours follow the clock of the server, like routines without a time zone.

## Note 2026-12-27: sooner and more often

The maintainer wants a more proactive Orbi that stays thrifty.

- An appointment with a start time in the newest calendar card of the day is its own occasion, told about 30 minutes
  before (1 to 35 minutes ahead at a tick). It does not wait for the gap or for a quiet chat, only for the hours and a
  free Orbi. Runs only for appointments have their own cap of four a day. An appointment that a one-time routine
  of the hour before already names is not said again.
- Limits replace point 6: ten runs a day (was four), 45 minutes apart (was two hours), not within 15 minutes of a
  message of the user (was 30). Night quiet and "never twice" stay.
- Orbis book their own wake-ups with one-time routines (point 9) and use check scripts (ADR 39) so a model only runs
  when there is something new. The prompts say so. In a check-in still only asking and looking, never acting.

## Note 2026-12-27: the server reads calendar and mail

Almost nothing arrived: the server knew appointments only from calendar cards in the chat and mail only from
mail routines, so two model looks a day were all there was for connected apps.

- At the two times of the look the server lists the primary Google Calendar (today and two days) and Gmail
  (inbox and sent) itself, read-only and without a model. Only an occasion wakes a model. Every other app, and
  any call that fails, stays with the Orbi's look as before.
- New occasions: two appointments that overlap, something that runs out tomorrow, a mail of a person that asks
  for something and has no answer, a finished job nobody answered.
- After three messages of its own a day only appointments still come.
- Occasions and noted reminders about money put into something are dropped.
- Such a message carries `byItself`, and the chat says so in one quiet line.
- Apple Calendar and Reminders of a connected Mac are read every two hours through the Mac bridge
  (`nudge/mac_calendar.js`, EventKit), only with a permission the user already gave: the script asks for its state
  and never requests one. Subscribed and holiday calendars stay out. A paused or sleeping Mac is skipped. The same
  appointment in Apple and Google is one.
- Changes the note above: while the user is writing, an appointment interrupts only 15 minutes or less before it,
  and never while another Orbi still owes a part of the answer.

## Note 2026-12-27: the "how do we go on" card

A question card marked `next` ([ADR 18](0018-one-card-for-every-question.md)) is no occasion.
