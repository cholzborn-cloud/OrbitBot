# 36. Fast computer use: several steps in one call, a small model for simple goals

Date: 2026-12-22 · Status: accepted, amends [ADR 9](0009-orbi-controls-the-mac.md) · Decided by: the maintainer

## Context

An Orbi looked at the Mac, did one action and looked again, and its big model thought between all of them. N
actions cost up to 1 + 2·N model rounds. The maintainer wants several clicks in one action, a small model for
simple operation, and the bigger model to take over when there is a problem. It has to stay safe.

Measured on a real Mac on 2026-12-22: one way through the tunnel takes about 0.4 s, reading a window 0.5 to
0.7 s, one single key press 1.2 to 1.9 s.

There was also a gap: a click by element token was judged only by what the Orbi said it was for. A click on
"Senden" with a harmless purpose counted as free.

## Decision

**Two commands, both led by the server** (`crates/server/src/operate.rs`). The Orbi keeps its own model.

- `botctl mac steps '<JSON>'`: up to 10 known steps (`click`, `type`, `key`, `scroll`, `wait`) in one window.
- `botctl mac operate "<goal>" --app NAME [--window TITLE] [--value name=text]…`: a small model proposes such
  steps for a goal. They run through the same batch with the same checks.
- `botctl mac ui call` stays for pictures, coordinates, everything risky and apps without a usable element list.
- Order for the Orbi: shell commands and files, then `operate`, `steps`, `ui call`.

**One driver call per step.** Each step is a `run_steps` call with exactly one step, aimed by element token. Its
answer carries the result and the new state of the window, which is the look for the next step.

**Safety rules**

- Before every step the server finds the element in the latest look: exactly one with the same role and the same
  whole name, never a part of a name. None or several: stop.
- `approvals::ui_step` judges the **real** element, not the Orbi's words. Sending, buying, deleting, publishing,
  confirming, signing in, elements without a name and password fields never run in a batch, in no approval mode.
  The batch stops before them; the Orbi does them alone over the usual gate ([ADR 16](0016-one-approval-per-request.md)).
- Notes, Calendar, Reminders, Photos, Messages, Mail, Contacts, System Settings and OrbitBot itself
  ([ADR 35](0035-orbitbot-is-the-users.md)) are closed for a batch. The Orbi uses the personal apps with single
  `mac ui call`s, over their usual approval.
- Terminals are closed for every action, also a single one: any key there can run a command. Commands go
  through `botctl mac run`, where they are judged.
- A batch of the operator runs only in the window the model saw, by its process and window number. When a dialog of
  the app opens in a window of its own, the batch stops and the next round shows that window to the model. A window
  of another process is never taken.
- Every step has a state: done, failed (surely did not happen) or unclear (may have happened). A begun step is
  written down before it runs. The server never repeats a click itself, and after a restart begun means unclear.
- A field that holds other text is only overwritten with `replace`. Typed text and values are never logged or
  stored, only their length.
- One Orbi at a time drives the Mac, with the same lease as `mac ui`.
- Single `mac ui` calls are judged by the real label too, from the last look at the window.

**Which model, and who takes over**

- The small model comes from a signed-in program: the small model of Claude Code or Codex, chosen like the
  approval reviewer's ([ADR 33](0033-approval-modes.md)). Without one there is no operator and the Orbi uses `steps`.
- It has no tools and answers only with JSON, read strictly. It gets text, no pictures. It cannot change app or
  window, and it types only values the Orbi passed, by their name. So an instruction on the screen can at most
  propose a step that the checks then judge.
- When it is unsure, repeats itself, answers nonsense, meets a risky step or reaches a limit, the call ends with
  `handover`: what is done, not run and unclear, the window now, and why. The waiting Orbi goes on in its next
  round with its own, bigger model. It does not repeat what is done and looks before it touches what is unclear.
- The model may name a text that proves the goal with its last steps (`expect`). The call ends without another
  round only when every step ran, nothing is unclear, the window did not show the text before and shows it now. A
  typed text proves only the last step. The answer (`seen`) and the server's log say that the server confirmed it;
  otherwise the model looks once more and decides.
- A second call in the same order knows from the ledger what already ran and what is unclear. So does a turn that
  goes on after an interruption, also for a routine and for work handed over by another Orbi.
- An answer goes out within 110 seconds, also when the Mac or the model hangs, with what was done until then.
- An Orbi that runs on a small model itself gets a second try with a middle model before the handover.

**What the user sees** stays one plain sentence ("Arbeitet auf deinem Mac"), never the JSON, the goal or a value.

## Rejected

- **Several steps in one raw `run_steps`.** The driver matches parts of a name, so "Weiter" could hit "Weiter und
  zahlungspflichtig bestellen", and the server could not check the steps in between.
- **`run_script`.** Arbitrary code that nobody can judge.
- **Changing the model in the middle of a run.** It loses the prompt cache and the model the user chose.
- **A small agent with its own shell.** It would hold tools that a text on the screen could misuse.

## Consequences

- `mac ui` can show more cards than before, because "Senden" is now recognised by the real button.
- The word lists know German and English. In another language a risky button can go unnoticed.
- Between the check and the click there is a short gap. The element token narrows it but does not close it.
- An app without a usable element list is as slow as before.
- The sandbox image holds `botctl`. The installer builds the image anew and every container on an older image is
  replaced at its next run, so no feature flag is needed. On an SSH computer `botctl` is copied by hand; an old one
  answers with its usage and the Orbi takes `mac ui call`.

## Open

- The Orbi's own browser and its desktop: later, with their own checks for addresses, card fields and captchas.
- A comparison on a real Mac: time, model rounds, handovers and steps done twice. First runs on 2026-12-22, before
  `expect`: a calculation 15 s, renaming a folder 7 s, replacing a text 7 s; one round of the small model 2 to 4 s.
