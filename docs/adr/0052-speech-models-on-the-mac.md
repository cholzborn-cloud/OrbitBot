# 52. Speech models on the Mac

Date: 2026-12-27 · Status: proposed · Asked for by: the maintainer ("two or three models, a recommendation, a really nice
page, so that you then have a really good speech model")

## Context

Dictation in the Mac app only knew Apple's recognition. The maintainer dictates elsewhere with Parakeet Ultra.

## Decision

- **Three models**, all `Q8_0` files by handy-computer: Parakeet Ultra (recommended), Canary 180M Flash (small) and Cohere
  Transcribe 2.0 (most accurate). Parakeet TDT 0.6B v3 is not offered: Ultra is the same model trained further, as large,
  with the same languages and fewer mistakes. Apple stays the choice without a download.
- **transcribe.cpp** (`transcribe-cpp`, MIT) runs them, linked into the app, on the GPU through Metal. It is the only new
  dependency, with CMake to build it. One runtime reads all three; Core ML and ONNX would need other files for each.
- **A process of its own.** The app starts its own program again as a helper. A crash in the model ends the helper and not
  the app, Apple steps in, and after five minutes without dictation the helper ends and its memory is free.
- **The download** only starts with a click, from a fixed commit on huggingface.co, checked by size and SHA-256 before the
  file gets its name. It goes on where it broke off and needs 1 GB left over afterwards; the room is looked at again while it runs.
- **Long recordings.** Canary hears about 40 seconds at once, so the helper cuts longer ones at a pause into pieces of at
  most 30 seconds. The other two do that themselves.
- **On the page of the Mac app also with the server in use.** The setup installs dictation on the server, so the models
  would otherwise stay hidden; "Use" changes the place to this Mac.
- **Only with an Apple chip.** Other Macs keep Apple's recognition.

## Consequences

- The licences (CC BY 4.0, Apache 2.0) ask for the names of the makers: the page has them with links, folded at its end.
- A new version of a model is a change of the list in `speech_models.rs`: commit, size and checksum.
