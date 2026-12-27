# OrbitBot prompt library

`CORE.md` is loaded for every Orbi. `modules/` contains rules for specific tasks.
Placeholders: `{{PROMPTS_DIR}}` (the library path as the Orbi sees it, resolved in `CORE.md`) and the user's name in four cases: `{{USER}}` (nominative), `{{USER_AKK}}`, `{{USER_DAT}}` and `{{USER_GEN}}` (put it after the noun: "der Mac {{USER_GEN}}"). The server fills them from Settings → Profile, or with "der Nutzer" when no name is set, and capitalises at the start of a sentence. Never write a name into a prompt. The server copies the library with the names filled in to `DATA_DIR/prompts`; that copy is what the Orbis read. `README.md` and `SOURCES.md` are not copied.
The server assembles the prompt in this order.
Identity (name, job, chat type, main Orbi) → core → memory → team → date and wake label.
The server checks file modification times and reloads changed prompt text without a restart.
The Orbi uses its file tool to read only the modules it needs.
A line that ends in `<!-- feature: WORDS -->`, or a module that starts with such a line, is only loaded when all words hold; `!` before a word means "not". `step7` is what the Orbi's `botctl` can do, `altbild` and `vorNNN` are an image older than 0.5.12 or 0.5.NNN (new commands go into lines with `!vorNNN`), `mac` is an Orbi that works straight on the user's Mac without a computer of its own. A line that is wrong there ends in `!mac`, and its replacement in `mac` follows right after it, so all other computers read the same text as before.
To add a module, create `modules/<topic>.md` and add one when-to-read line in `CORE.md`.
Say in the commit where a changed wording comes from. The maintainer's own log of the sources (`SOURCES.md`) is not part of the public repository.
