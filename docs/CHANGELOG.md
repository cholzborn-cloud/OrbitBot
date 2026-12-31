# Changelog

## [0.5.18] - 2026-12-31

### Changed

- **Settings → Approvals** has a new look: the three modes stand side by side and are chosen with one click, "Ask first" is open
  at once with all its switches, and the rarer rules are together in one card below
- **Settings → Dictation** has a new look: on top a large microphone to try it, with what was heard right below, then the speech
  models with a sign for in use, ready and not loaded yet. Origin and licences fold out at the end
- The update has a new look: the button in the sidebar says **Update**, and its card shows right away what is new, how far the
  download is, and one button to update

### Fixed

- Dates at the start of several lines, such as "3. Januar" and "7. Januar", now show their own day in the chat and keep it in
  previews
- Code blocks inside a list are now shown as code, with their indentation and a copy button
- File names with umlauts, such as "Prüfung.pdf", are no longer cut apart
- Short code with a slash, such as `origin/main`, `/compact` or `1/2`, is now shown in full instead of only its last part
- A code block whose first line carries extra details, such as a title, no longer turns the rest of the answer into code
- With the same chat open in two tabs, sending, replying or attaching in one no longer silently removes the files attached in
  the other
- Groups: If you tap an answer on a question card and write something else right away, the Orbi still finishes the job the
  answer belongs to
- Groups: When two Orbis each ask about their own part and you type one answer for both, both finish their part
- Groups: After you stop a group, your next message goes to everyone again and no longer counts as the answer to a question
  card of the stopped work
- Groups: If you tap an answer on a card after a stop and then pause that Orbi, it goes on with your answer when you resume
  it
- Groups: While a question card waits for you, a side question to another Orbi no longer starts the part that depends on your
  answer
- Groups: Your answer to a question card of a group routine is kept when you pause the Orbi, and it goes on after you resume
  it
- When an Orbi you handed work to fails, runs out of time or is stopped, what it had already sent still reaches the Orbi that
  asked
- A mail to more than 50 people goes to all of them: drafts are never cut any more, and one that is too large (over 500
  recipients per field) is refused with a clear message
- Stopping a handoff closes only the approval cards that belong to it; cards for something you asked that Orbi yourself stay
  open
- Files with spaces or brackets in their name, such as "Invoice (1).pdf", now travel from one Orbi to another
- An Orbi is told which files did not come along in a handoff (over 25 MB, or more than 10), instead of missing them without
  a word
- Handoffs that were waiting when the server was off or the Mac slept no longer expire right after the start
- When your Mac was away, an Orbi now keeps its promise to go on once the Mac is back, also when it asked another Orbi in the
  same chat
- A plan that waits for your Mac is no longer dropped after 12 hours
- An Orbi is no longer told to go on while its question to you is still open or the next step is yours
- A plan is no longer forgotten when work for another Orbi or a group was waiting behind it
- “Clear chat” no longer claims that the Orbi is working when only the rest of a finished request to another Orbi was left
- In a very long chat, a second message sent while the Orbi waits for its quiet summary no longer throws that summary away;
  the Orbi finishes it and then answers both messages
- While an Orbi waits for the summary of a very long chat, the chat shows at once that it is working, with the stop button
- "Forget that" now works in groups: a forgotten message is no longer repeated to the members as earlier history, and the
  notes of all members about it are removed
- When a provider reports a usage limit without a time, the chat keeps one line with the current time instead of adding a new
  one on every try
- The button to go on with another program no longer stays in the chat when the limit ended while OrbitBot was closed
- The end of a usage limit no longer changes a "How do we go on?" card in the same chat
- The button to go on with another program now also appears when another Orbi has to wait longer for the same program
- With RUN_TIMEOUT_MINUTES set, the next run starts only after the timed-out one has ended on the computer, or after 30
  seconds at the latest
- A change in the app that you allow hours later now goes through: your yes counts for an hour from the moment you give it,
  and the same card no longer appears twice
- In "Auto", a change an Orbi makes in the app is reviewed once instead of twice, so it no longer gets stuck without a card
- "Always allow" is only offered on approval cards where it really spares you the next card. It is gone from clicks on the
  Mac screen, changes in the app and page loads after private data was read
- When an Orbi asks for several approvals at once and one item is wrong, the error now names the right item, so its card
  reaches you sooner
- The browser guard now also asks before final order buttons such as "Place your order", "Jetzt bestellen", "Jetzt zahlen"
  and "Submit payment"
- Moving money at a payment service now also asks when the Orbi uses `curl -sX POST` without data or HTTPie (`http`, `https`,
  `xh`)
- Publishing or deleting behind a tool that brings the keys (`doppler run --`, `aws-vault exec … --`, `dotenv --`,
  `cross-env`, `mise exec --` and similar) now asks like the command alone
- Searching for words such as "unlink" or "truncate" with grep or rg behind `xargs`, `timeout` or `time` no longer brings a
  deletion card
- A login saved with a website such as "otto.de", without https://, can now be used to sign in. Entries saved before work too
- Logins from 1Password no longer stop when the website sends the browser on to www. or to its own sign-in subdomain
- If 1Password fails or its key has expired, the chat now says so above the secure form instead of only claiming that nothing
  is saved
- If several 1Password items have the same title, OrbitBot takes the one that belongs to the website
- When a website refuses a login, your Orbi now points you to the vault to correct it and tells you not to write the password
  in the chat
- Spaces around copied user names and keys are no longer saved, and a key saved with one is still hidden in command output
- Two open pay cards at the same shop: a card whose checkout was replaced by a newer purchase no longer pays that other
  purchase. It closes, nothing is paid, and the Orbi puts the purchase together again with a new pay card
- "Not now" after the server has already clicked Pay no longer shows the order as not ordered. It is marked as unclear, and
  you can still say that it was paid
- Card details no longer stay in a shop's form when the shop only changes the page address after the click: the fields are
  emptied before the Orbi goes on
- If the Orbi looked at another page of the shop in the meantime, paying from the card opens the checkout again instead of
  asking you to pay on the screen
- A price watch for a size or colour now follows exactly that one, also when the shop lists sizes as separate offers or
  products; a half size such as 42.5 no longer counts as 42
- A price watch for a link to one variant now watches that variant instead of the cheapest one on the page
- The price watch now reads the same prices as the product card, so fewer pages are rejected as unreadable and members'
  prices no longer count
- A sold-out article no longer reports a price hit; you hear about it once it can be bought at that price
- Very large shop pages can now be watched, and an address that only redirects in a loop is refused right away
- Reading several large shop pages at once no longer fails as a whole
- Place cards no longer take the phone number, website, opening hours or map point of another place just because both names
  share a word such as "Pizzeria"
- Several places recommended from the same article no longer all show each other's photos
- A card that is sent a second time no longer stores its pictures again
- A place without readable opening hours no longer says "Open" for good: an hour after the card was shown the claim is gone
- The assistant no longer searches for photos of places beyond the twelfth, which the card could not show anyway
- A weekday named together with a date ("Saturday, 9 January") or with "next week" now means that day on place and weather
  cards, not simply the next such weekday
- "Reserve a table" no longer offers times on holidays or dates when the place is closed, and uses the holiday hours where
  they differ
- Place cards take holidays into account when they say when a place opens next, and for opening hours that run past midnight
- "Today" and "Tomorrow" in an open chat now move on at midnight
- A Mac that does not allow access to Calendar or Reminders no longer hides the appointments of a calendar card, so the
  reminder before an appointment still comes
- If you send a lot of mail, Orbi no longer asks about older mails as unanswered when your reply has simply dropped out of
  the list it reads
- The note that the mail limit is full now appears at most once in six hours instead of every few minutes
- Changing the mail trigger of a routine no longer blocks chat messages, question cards and other routines while the mailbox
  check is slow
- Showing an Orbi a task no longer gets stuck when your new message arrives while its browser is still opening
- If nobody shows up for a lesson and no page was opened, the Orbi is no longer told that you showed it the task
- Tapping "Gerade nicht" on a lesson no longer makes the job you asked for disappear: the Orbi carries on or tells you what
  is missing
- Ending a lesson no longer marks another open "your turn" card as done
- Searching your notes now shows the part of a long line that contains the word you searched for
- Forms in a page an Orbi built (a quiz, a to-do list, a calculator) work in the preview in Chrome, Edge and on Android too:
  Enter and the button reach the page. Nothing is ever sent anywhere
- A click on a link to another site or file in the preview leaves the page as it is and says that the preview loads nothing
  from the internet, instead of showing the browser's error page and starting the page again
- In the Mac app, "Open with" shows its menu in full screen too; before, the page vanished and no menu appeared
- An HTML file made of very many short comments no longer blocks the server when its preview opens
- Straight on a Mac, an Orbi's browser now stays open for 30 minutes when a login waits for a code or a confirmation on your
  phone, so the page is still there when you answer
- Pause, Stop or a new message now also ends a login that is being filled in: nothing more is typed or pressed, and no new
  browser opens
- When a login form does not accept the password, OrbitBot removes it from the page before the Orbi looks at it again
- The sidebar keeps showing "Needs you" while a question is still open, even when another card arrives in the same chat
- A routine that finds nothing no longer leaves its instruction as a group's latest message, moves the group up or brings it
  back from the archive
- A group's preview and place in the sidebar no longer jump back when an older message is updated
- The look you choose during setup stays until setup is saved or closed
- Pressing Enter after clicking into the “See everything new” window no longer restarts the app when the last Orbi finishes
- “Update” no longer locks the app while an even newer version downloads in the background; the card shows the progress
  instead
- The message “The update did not work” now stays until you act on it, even while the app loads that version again
- In the browser, a click on an approval tile is no longer lost when the page redraws while you press
- In windows and settings, Tab now reaches rows that fold open, such as "More" in a routine, so they can be used without a
  mouse
- On a product page, Tab no longer gets stuck before "Buy now"
- When saving in a window fails, the keyboard focus returns to the button and Tab stays inside the window
- On a Mac without a container, when OrbitBot ends an Orbi for using too much memory or too many programs, the chat now says
  so and suggests splitting the task, instead of saying the computer cannot be reached
- In the English app, a price watch that is blocked by the shop or gets error pages now says so in English
- In the English app, the card that asks for the 1Password service account key now has an English title
- A finished dictation no longer pulls the keyboard out of the settings, a dialog or another chat into the message box
- The microphone appears in the chat as soon as a speech model has finished downloading, even if Settings were closed
  meanwhile
- “Use”, “Set up” and “Turn off” show their effect at once while another speech model is downloading
- Settings no longer jump back to the top when a page updates, and the “Mac” page can be scrolled while a model downloads
- Setting up Apple speech recognition no longer switches dictation from the server to the Mac; “Use” does that
- After an error in a speech model, the next recording starts it fresh instead of failing again and again
- If a speech model stops in the middle of a long recording and Apple's recognition cannot step in, you now get the text
  recognised so far with a note, instead of only an error
- If you chose Apple's speech recognition, a newly downloaded model now waits until you click "Use"
- Large files that an Orbi puts on a USB stick or an external drive (exFAT, FAT) are no longer copied a second time at the
  end, so they need their space only once and no longer end up there twice
- Orbis should now be able to save files on network drives that do not offer Apple's full disk sync (many NAS and Windows
  shares)
- When an Orbi replaces a file on your Mac, the file keeps its permissions: scripts still start and private files stay
  private
- If you move or delete the folder of a delivered file on your Mac before OrbitBot has tidied up, the transfer now ends with
  the right reason instead of retrying forever, and the Orbi keeps its copy
- Setting up a new server: when the network breaks off during the upload, the next try works right away instead of hanging
  without a message
- Setting up OrbitBot's own computer on the Mac: the first download of Ubuntu now shows its progress and goes on by itself
  after a short network break. On macOS before 26, a broken download is no longer reported as a Mac that is too old
- When an app update is refused because of the server, the English message now names the real reason: the server does not
  answer, or it has too little free space
- Quitting OrbitBot while its own computer is still starting now shuts that computer down, too, instead of leaving it running
  without the app
- Your own command-based MCP servers built with the Python SDK now finish their tool calls instead of stopping halfway
- A command-based MCP server started through npx no longer stays behind after each call
- A valid Codex API key is no longer shown as rejected because an old ChatGPT sign-in ran out
- Disconnecting an account whose sign-in is still open now lets its card in the chat offer a new link
- Setting up a server no longer gets stuck when one of its package sources is unreachable: after a minute of trying, OrbitBot
  goes on with the sources that work
- Dictation you removed from the server stays removed: an update no longer installs it again and frees the space an earlier
  update took for it
- Before the Mac app updates itself, it now checks the free space on the server more closely, so it no longer ends up newer
  than a server that has no room for the update
- The note that the update of the programs waits for room disappears as soon as a later update has installed them
- When an Orbi deletes another Orbi that still had an open or unclear order, a line in its chat now names the shop and tells
  you to check your bank or the order mail
- Deleting an Orbi now also ends its open plan in a group when nobody else is working there, so the group chat can be cleared
  right away
- When the disk is full, the nightly memory upkeep no longer asks the model again every ten minutes
- When an Orbi's file list cannot be read, the tidying of old copies now leaves all of its files alone instead of deleting
  files of the chat
- The chat list shows the subject of a mail draft or the name of a file instead of the Orbi's job
- On a phone, tapping a message now shows react, reply and more
- On a phone, picking another chat closes the details panel, so you see the chat right away
- The newest message stays in sight when the window gets smaller or you turn your phone
- The look you pick during setup stays after a reload
- The avatar color shown during setup is the one you get
- Very long names no longer push an empty chat out of the window
- On an iPhone or iPad the page no longer zooms in when you tap a field
- Setup fits the narrowest phones, and wide initials stay inside the profile circle
- In a narrow window the keyboard keeps its place when you close the sidebar or pick a chat
- The Puffee figure now has its name in the Orbi editor too
- Changing a routine: a quick look at "Once" no longer replaces a special schedule with "every day at 8"
- A new or renamed category keeps the name you typed when the connection fails, and says when the category was deleted in
  another window
- The picture above a group chat updates right away when a member is deleted or gets a new look
- The open list of all routines no longer shows routines of a deleted Orbi, a deleted group or an old name
- The question before handing over the coordinator role now reads as a proper sentence
- Settings stay where you scrolled to when you flip a switch, unfold a line or start a download
- A settings hit in the search now takes you to the right place on the page
- When you give an Orbi its own approval rule in one window, other open windows show it right away
- A double click on the microphone in Settings > Dictation no longer ends the recording at once
- Before you turn off Apple's speech recognition or delete a speech model, OrbitBot tells you what you can still dictate with

## [0.5.17] - 2026-12-30

### Added

- The Mac app has a page **Settings → Dictation**. On a Mac with an Apple chip you download a speech model there with one
  click, such as Parakeet Ultra (740 MB, recommended), and try it at once. Your recordings stay on the Mac, and Apple's
  recognition remains a choice without a download
- Groups: an Orbi that needs a decision asks with a card to tap, as in its own chat. Tap or just write your answer: only the
  Orbi that asked goes on, the others read it. If two ask the same, one card stands there
- An Orbi built a game or a web page? A click on its card opens it right in OrbitBot, ready to play, also from the **Library** on
  the right and on the phone, with full screen, reload and download. The page runs sealed off: it cannot reach your login, your chats or
  other files, and loads nothing from the internet. High scores last until the page reloads or closes

### Changed

- The preview of an HTML file shows the running page instead of its source text
- Shopping: an Orbi reads up to four shop pages at the same time. A shop that does not answer no longer holds up the others

### Fixed

- Shopping: a shop page that leads to a private or local address, for example your router, is turned away
- Groups: a question that needs one answer gets one, also when two Orbis start at the same moment. If you want several
  opinions, say so ("each of you", "disagree with each other", "one for it, one against it")
- A very long chat is summed up right after the answer, also when you write again within seconds. Before, it could keep
  growing until you took a break
- Bold letters inside words in italics, such as a Latin ending, show as bold. Before, stars stood in the sentence
- A text to copy wraps inside its box instead of running out on the right. Long lines of code still scroll and now fade
  out at that edge
- Tables on a narrow window: columns wrap first. If some still do not fit, an arrow at the top brings the next ones
- The line about what an Orbi is doing ends with "…" when there is no room for all of it
- In light mode the words of a working Orbi, comments in the preview of a code file and the file icon in your own
  message are easier to read. The preview of a text file no longer colors words as if they were code
- Once you told an Orbi to do something outside its job itself, it did the next thing of that kind without a word. Now it
  names the right Orbi again when the task is a new one
- On this Mac the browser of an Orbi keeps at most about 100 MB of visited pages instead of up to 1 GB
- A submenu you opened with a click and closed at once with Escape no longer opens again by itself
- Settings on a narrow window: long German words such as "Bildschirmaufnahme" break at a syllable
- Chat: when you add something to an order while other Orbis work on it, a note about what is still missing no longer
  appears in the chat as if it were the answer
- Shopping: a card and the cart show what you pay for the article. A price per square metre or litre, or a price that
  needs a voucher or a subscription, no longer takes its place. The price watch
  does not take one for a drop either
- Shopping: two shops from one price comparison each show their own price. Before, both had the lowest one of the page
- Shopping: more cards have the picture of the product, also when the Orbi names its color or size. The logo of a shop or
  an empty stand-in picture is never shown as the product

## [0.5.16] - 2026-12-30

The first public version. What OrbitBot is and what came before is in the sections below.

### Added

- Each Orbi keeps to its job: the main Orbi hands work out. Ask the wrong Orbi and it says who is responsible and passes
  the job on with one click, or does it itself if you want
- **Settings → General → Working at once**: choose how many Orbis work at the same time. OrbitBot recommends a number for the
  computer they run on and warns when yours is very high
- Finished files come as a card in the chat and stand on the right with its files. If the file lies on your Mac, a
  click in the Mac app opens the original
- Products: choose color, size and more when the shop's page offers it. Exactly that variant goes into the cart
- After a larger result a card can offer two or three next steps. Just write on and it goes away
- An Orbi can move large finished files, up to 20 GB, to your Mac, also when the Mac comes back later. Its own copy goes
  only after the check

### Changed

- **Plugins → Mac** lists only eight apps by Apple: Calendar, Reminders, Contacts, Mail, Notes, Messages, Photos and Music.
  Orbis can still use other apps, macOS then asks
- With **Proactive** on, the main Orbi also speaks up when appointments overlap, something runs out tomorrow or a mail
  with a question waits for an answer. **Reached out on its own** stands above such a message. After three a day only
  appointments still come. The server itself reads only Gmail and the main Google calendar
- The live line speaks in the first person, is there at once and changes less often
- **Activity** on the right lists the routines of the Orbi again and starts a new one with one click
- Directly on your Mac, **Activity** says that the work computer is this Mac without a live screen. This line and the one of
  the browser lead to what is different there
- **New routine** says so when no program is signed in and leads to the sign-in
- The right side has two tabs, **Activity** and **Library**. Files can be searched, sorted and filtered
- Groups have a **Library** too, with every file of their chat. The right side stays open when you switch to a group
- In a group Orbis ask in their text. Before, the question card stood in the Orbi's own chat, where nobody looked for it
- Messages, pictures, videos and files in the chat have a new look, and the preview fills the window
- Text and cards of one answer stand close together and have one width. New cards no longer push down what is already in
  the chat
- When buying, one sentence comes with the pay card and no text after it
- Product cards have no heading any more
- Orbis ask when a request is really unclear. Small things they still decide themselves
- Orbis answer more naturally: first what matters to you, with one clear recommendation
- Temporary files are only tidied when space runs short
- In *Auto*, a 1Password login on its own website goes through without a check
- *Auto* asks less: taking off a label or a reaction, sorting tasks, keeping an expense or writing into a chat brings no
  card. What you order in a connected app in plain words ("Lösch den Termin beim Zahnarzt") is only looked at quietly
- Deleting temporary files and build folders on your Mac (`node_modules`, `.next`, a `dist` that Git ignores) no longer asks.
  Where Git tracks something, a link leads out or a repository lies inside, the card stays
- A card for deleting in a connected app says what goes: "Deletes an event permanently: Google Calendar"
- *Auto* misses less: money moved by a program or a script, bookings, deleting through a service's address, mails and
  chat messages sent by code, and files shared with somebody are checked or ask
- All menus open and close with the same movement
- A chat with new messages has a plain blue dot, without a number
- Only messages of one sender join with tight corners. Cards and files stand on their own, each with all its corners
- Everything that waits for the server shows it at once and keeps moving, also with *Reduce motion*. A sent message stands in
  the chat at once, and large pictures and PDFs show that they load
- Programs that need a terminal of their own no longer run in Codex, because what is typed into them could not be checked

### Fixed

- An Orbi that answered another one took along files it had made for you or for another job. Now only the files of that
  job go along, in the chat, on the page of the pair and in chains of routines
- The same sentence came twice, first without and then with its picture. Now it is one message with the picture
- When an Orbi asked again for the address of one purchase or to connect a plugin, two equal cards stood in the chat. The
  new one now takes the place of the old one
- Bold inside italics, and the other way round, shows without raw stars, also while the text is being written
- If both are in "Auto", an Orbi you asked can have another one search the chats or read a direct chat without a card, as
  far as it may look itself. Groups it is not in, and what two other Orbis wrote each other, still ask
- When a handoff waits for your approval in another Orbi's chat, the chat you asked in says so and leads there
- Without its key (`vault.key`), after a backup of only the database or a full disk at the first start, OrbitBot starts and the
  vault says what to do. Before, nothing started. Keys and entries are never replaced
- A letter cut in two in its memory no longer lets an Orbi begin with no memory at all
- On a full disk, bringing back a memory entry keeps the old memory whole, and a new brain note leaves no half file
- An Orbi that works for another one asks once per job to search the chats: a no counts for other search words too
- A result that came after a handoff no longer appears above the handoff line
- The weather card names days, hours and the sky in English after an English question, and an answer that comes late keeps the
  language of its own question
- "Stop" ends only the job that runs in the chat, with what the Orbi handed on for it. Older handoffs go on, and the line in
  both chats says when one was stopped. "Stop" beside a handoff ends just that one. Stopped work ends with a quiet line "Stopped"
- A script that only cleans up the text of a web page no longer asks whether it may send login details
- An Orbi that gets a job from another one again says in its own chat what it was asked
- In a group nobody sums up what another Orbi summed up already, and "what do we all watch on Friday" no longer makes
  every Orbi answer
- After a job was handed on, the chat no longer says a second time that the other Orbi works on it, and such a sentence is
  never the result of the job
- **Stop** no longer takes a due reminder with it: the reminder comes right after
- The cart shows one shop once, also when its products name it differently ("21run" and "21run.com")
- Routines: a paused one keeps its place in the open list, and times read like "every 2 hours from 14:00 to 22:00"
- Two messages in a row, and the program ends without a word: the Orbi is reminded of both, in full. Before, the
  reminder named only the start of the newest one, and the other stayed without an answer
- A message stayed without an answer and without a word why when the Orbi ended empty and an older order still waited,
  when the late answer to the message before came below it, or when a pause fell into that moment
- Messages written during a usage limit are no longer lost when a message in a group, a new message or a restart cuts off
  the turn that was to answer them
- An order that had to wait behind newer messages and then ended without a word is asked again or named in the chat.
  Before, the answers to the newer messages counted as its own
- An order that waits for a usage limit is no longer forgotten when one new message cuts off both its continuation and
  another message
- Long chats and several Orbis at work no longer make the app stutter, above all on the Mac: sending into a long chat and
  loading older messages no longer stop everything for seconds, and moving Orbis need clearly less of the processor, also
  at rest. All movements stay as they are
- A message sent just before the page was reloaded no longer stands in the chat twice, once as not confirmed
- A map or picture that cannot be loaded no longer has its card built anew with every message
- Places: asked about Saturday, a card says whether the place is open on Saturday, no longer whether it is open right now
- Product cards get price, picture and stock also from shops that name the brand apart from the product
- Places show photos, no icons or scanned menus from their website
- A closing time the Orbi has just read beats older hours of the map
- An Orbi can correct the "from" price of a comparison site when it belongs to another model
- The hotel list says when the price is for a bed in a shared room
- A map no longer shows the numbers of its places twice
- Shopping: "The cart is empty" no longer stays above a cart that has something in it again, and a product tile no longer
  repeats words of its name below it or says the number of colors twice
- Shopping: a card shows the price of its page and a range as "from"; what is sold out cannot be bought; a wished color or
  size is chosen; one order never mixes shops; a new price replaces the open pay card; a paid order blocks no other
- A correction you send while another Orbi already works on the job reaches it, and its result still comes. Before, the chat
  said that no answer came
- PDFs on the Mac: the arrow in the bar saves the file, and Escape closes the preview also after a click into it
- Wide tables fade out where columns are out of view, brackets in formulas grow with the fraction, and a long file name
  ends with three dots
- A click counts also when the settings or the right side are redrawn at that moment
- A paused Orbi no longer blocks the routines of its group: they run without it and it makes up for nothing. When all are
  paused, the run stands in the history as *Skipped* with the reason
- After *Stop* in a group, a member that was waiting for another Orbi no longer adds an answer
- An Orbi taken out of a group while it works no longer writes into it
- An Orbi that shows a draft or another card of its own chat during group work still answers in the group
- In groups an Orbi's name no longer stands a second time in front of its text
- Mac: the menu bar opens the chat that has the approval, also when the work came from a group
- Mac: signing in to Claude Code with your account works again. The code from the browser was typed in but never sent
- The sign-in window shows that it is working while it gets ready and while it checks the code
- A click beside the sign-in window or an early Enter no longer ends the sign-in, and the code field has the keyboard when
  you come back from the browser
- A slow check of the code is waited for (up to 40 seconds). A refused code is named as such on a server too
- The page that asks for the key of a new server speaks the language of the browser
- With **Proactive** on, an offer such as "Shall I move one of them?" is no longer held back at the first try
- Orbis name the buttons of a card as they are ("Erledigt", not "Fertig"), and in a group they give products as text with
  price and link, because product cards stand only in the direct chat
- A sign-in or an installation goes on when the server is out of reach for up to a minute, before it gave up after a few
  seconds
- In a narrow window the reason why a Composio key was refused is in view
- Setup: a pasted Composio key shows that it is being checked
- Signing in to Claude Code: half a code or a web address in the code field is named at once, and the next try goes to the
  same sign-in
- After private data was read, loading pages and writing files no longer show a card in *Auto*. A command that sends data
  or a file is still checked
- A one-time routine that was missed no longer stands as *Done* on the right
- A reminder arrives on time with its words, also at the usage limit or when the program is signed out. Other routines say
  on time that they come later. What failed signed out runs once after the next sign-in, what is outdated is only named
- After a journey the server on your Mac uses the new time zone at once. Routines you already have keep their time
- Mail routines no longer lose a mail that could not be saved or that Gmail lists late, and the chat says when a mailbox is
  out of reach for hours
- Directly on your Mac, the search no longer offers purchase limits, which do not exist there
- Switches in the settings flip at once, also while saving takes time
- Settings in a second window follow changes to Proactive, exceptions, the vault, skills and own MCP servers
- Editing an Orbi or a group no longer undoes what another window changed meanwhile, and an Orbi deleted there does not come
  back
- A file let go beside the chat no longer opens in place of OrbitBot
- A video, sound or picture the window cannot show is a file card with its name instead of *File not loaded*
- Files with very long names can be attached. A waiting file that was deleted meanwhile says so
- A file sent in one window leaves the message box of the other, where removing it deleted it from the sent message
- Two quick choices in the settings: the last one counts. A choice that could not be saved says so, also on another page
- **Working at once** and typed shared instructions survive a reload or a change of language right after
- Escape asks before it throws away what you typed into a window
- On the Mac the vault no longer offers a payment card, which it cannot keep there, and Usage names only programs the Mac has
- The search finds *Working at once*, *Reset settings*, the memory summary and the Mac apps
- Every message gets an answer, or a note with **Try again**
- When even a second try stays silent, the chat says so again
- An Orbi that only says it will look and then stops still brings a result or a clear note, also when a task it handed on
  comes back without a word
- After **Done** on a card you see what the Orbi says, and a question answered in your own words stays in the chat
- The same request no longer stands in the chat twice, and reports of a Claude Code helper no longer appear as the answer
- Reactions show on messages with cards, and prices on flight cards look the same everywhere
- Files that Codex writes with a patch are checked like any other writing, also a script that is started later. Commands that
  Claude Code watches in the background are checked, too
- If the check of an action cannot run, the action is stopped. A Codex version that does not know the needed switch says so
  in the chat
- While reviewing on the Mac, Codex can no longer write files
- **Run now** pressed twice starts one run, and routines and handed-on tasks that were interrupted go on
- A routine keeps its run when the chat is cleared or the server restarts, and a failed deletion no longer keeps it busy
- Transfers to the Mac: an Orbi sees and stops only its own, and a returned file stays safely in its work folder
- A pause or taking over the screen just before an Orbi starts now holds, and no message is lost while it prepares
- An address for a gift no longer becomes the default address, and a new address reaches the pay card
- Sending a message no longer makes the chat jump
- Directly on your Mac, a command of an Orbi can change neither the app itself nor an update that waits to be installed
- When an update does not work, the app before is checked before it comes back. A changed copy is not used, and a message says what to do
- In *Auto*, a script with a strange character in it, or one that goes online without a web address, is looked at like any other
- Long chats with Claude Code use far less of your limit, and the Orbi keeps the thread: older parts are summed up quietly
  after an answer, never while you wait for one
- An Orbi finds earlier things by itself: old messages, shown lists with their prices, decisions. Newer ones come first, and
  slips do not matter. Say "forget that" and it is gone from its search and its notes, too
- When the Mac runs out of space during an update, OrbitBot says so and tries again later
- The sentence above a handoff is no longer cut off in the middle of a word
- A card stays German when you type "is" for "ist"
- A shop that names its pages after the product appears on the card with its address
- What you ask an Orbi to forget also leaves its work log
- An Orbi's name with **@** in the text above a card shows as the Orbi, like in any other message
- **Remove OrbitBot** on the Mac also deletes what the page kept, such as a message that was never sent
- Removing OrbitBot from a server: a wrong account name removes nothing, and data in a folder of your own is named

## [0.5.15] - 2026-12-27

### Asks less, and what that means

- *Auto* no longer asks for everyday work, also not for reading private data, changing your files or steering apps. A card
  stays for money, deleting for good, publishing, login details that leave the computer, a saved login on another site and
  your *Always ask* rules. Deleting or publishing that you asked for yourself needs no card. A second AI still looks at a few steps, such as messages to others and ways out of the Mac's lock
- A saved login on its own site is filled without a card in *Auto* and *Allow everything*
- The vault can keep the security code of a card, encrypted, if you enter it. Every purchase still needs your approval, or a
  routine with a limit you approved (no shop is enabled for that yet)

### Added

- Ask any Orbi about something another one did: it searches orders, results, chats and files and shows the picture. Runs
  that a mail, a webhook or a check script started cannot read other chats
- Mac: **Settings → Plugins → Mac** connects Calendar, Mail, Notes and other apps, each with one click and the question of macOS
- Mac: dictation can run on the Mac, with Apple's on-device recognition, instead of the server. New and not yet tried with
  real speech
- Sidebar categories for your Orbis: right-click an Orbi, then move or fold the categories
- When a usage limit is full, one tap on **Continue** goes on with another signed-in program (direct chats). Usage shows
  what is left where a program reports it; Cursor and Antigravity report nothing
- A new window *This is you* for the summary of all Orbis, and a new memory window for each Orbi

### Changed

- With **Proactive** on, the main Orbi looks more often (up to ten times a day) and tells you about an appointment that
  stands on a calendar card in its chat, about half an hour before. Orbis are told to set a reminder when you name an appointment in a chat. Night quiet stays. Proactive now
  also switches the nightly memory tidying
- Orbis use your connected plugins before the browser or the Mac
- Approval cards say in one sentence what would happen, where OrbitBot can read the step; the command is under Details.
  *Always ask* rules now hold whatever the reason for the card
- On your Mac, scripts are read before they run and judged like a command. What cannot be read asks, also in *Allow everything*
- Before an Orbi replaces a file on your Mac, OrbitBot keeps the old version for up to 30 days in its own folder
  (`~/Library/Application Support/OrbitBot/Sicherungen`). When that is not possible, *Auto* asks
- Movement in the app is calmer and livelier: Orbis blink and look around, messages glide in, categories fold
- Settings are shorter: Appearance is part of General, one switch for all notifications, the approval modes are a dropdown
  and a change of the default moves every Orbi you did not set by hand
- Plugins are there at once, all of them, sorted into categories. Programs and signing in look new
- Mac: the menu bar shows your main Orbi, open approvals and the recent Orbis. **Pause Mac access** is now the switch
  **Orbis may use this Mac** under **Settings → General**; the Mac log is no longer in the menu
- Mac: the app looks for updates every two hours and when you open it. The update is a small pill at the blue button that
  says when Orbis are still working
- *What is new* shows one news per page. Lists and menus have more room

### Fixed

- A second right-click closes every context menu
- What you opened on the Approvals page stays open after a reload
- Mac: a permission for Automation is shown as allowed
- Saved card details are filled more reliably when a field appears late or reformats the date (checked on test forms)

### Changed

- Tabs and small choices have no box around them any more: only the chosen one stands on a pill, and all are a little smaller
- The settings and the vault use lists instead of rows of pills; the plugins keep their pills
- The chat is wider, and the sidebar is as bright as the one in the settings
- Text fields can no longer be dragged larger
- Routines are made by writing to an Orbi in the chat; the right panel no longer shows routines or the Mac line, the overview is in the search (Cmd K) under "All routines"
- The right panel begins with "About": the job of the Orbi in five lines, the rest behind "Show more". The memory moved out of the panel; it is under **Settings → Knowledge** and in the search
- The plus in the chat holds only four things: files, folders (one entry in the Mac app), "Mention" and "Plugins". What an Orbi may do without asking is now under **Settings → Approvals**, one row per Orbi

### Fixed

- The search opened right after the settings keeps the cursor in its field

## [0.5.13] - 2026-12-26

### Added

- The Mac app updates itself: it looks at the releases on GitHub, loads a newer version in the background, checks its signature and
  shows a blue button at the foot of the sidebar. One click shows what is new, swaps the app and updates the server.
  You can also look yourself (**Settings → General** or the OrbitBot menu) and switch the automatic look off
  ([ADR 42](adr/0042-the-app-updates-itself.md))

### Changed

- The sidebar has more room: the names and previews start and end where the eye expects them, and it can no longer be
  drawn too narrow

### Fixed

- The figures of the Orbis stand in the middle of their circles, pills and cards everywhere
- An Orbi no longer answers your own message with the word that is only meant for a routine without news
- A morning overview says which part it left out
- Adding a folder to a message says how many files were left out, and why

## [0.5.12] - 2026-12-25

OrbitBot gives you a team of AI assistants, the Orbis. Each has its own chat, memory and files and, on a server or in the private VM on your Mac, its own computer; directly on the Mac each works in a locked folder of its own instead. They work in groups, hand work to each other, run routines and use your apps, and you choose how much they ask. The [tour](tour.md) shows it, [Install](install.md) sets it up, and the [security notes](legal.md) say what you should know first.

### Added

- At night OrbitBot tidies what the Orbis remember, carefully: a list item that stands twice in a row, sign for sign, goes, and in the work log a dated step a later entry has finished. Nothing is rewritten. Under **Settings → Knowledge** you can switch it off, bring removed entries back for 30 days or delete them right away
- A routine that finds nothing new no longer writes into the chat: the run stands in its history as "Nothing new", in groups too. In the routine you choose under "More" whether it always writes, only when there is something new, or as its Orbi sees fit. Routines you already have run as before until you choose, and an error is never silent
- A routine may have a model of its own (in its form or `botctl routine add … --model`). The chat keeps its model and its conversation; when the model is gone or its program is signed out, the Orbi's model does the run and the chat says so
- A routine may look first whether there is anything new: a small script its Orbi writes runs before the model. Nothing new costs nothing and writes nothing; the form shows the script and its last result. It is there to look: whatever would need an approval is refused, and a script that breaks is told at most once a week and never counts as "nothing new"
- A routine may hand its result on: up to three Orbis work on with it one after the other, each with its own job. The result is in the chat of the last one; with nothing new nothing happens, and an error is told
- OrbitBot runs directly on this Mac, without a server and without the 30 GB of a VM. It needs Apple silicon and about 3 GB; tested on macOS 27 only. The server comes with the app, and macOS locks each Orbi into its own folder. Missing there: watching live and showing a task, paying by OrbitBot, Cursor and Antigravity, dictation, 1Password and plugins that start a program. It protects less than a server of its own or the VM ([Install](install.md#directly-on-this-mac))
- Orbis use websites with your Google Chrome, without a window and with logins of their own, apart from your Chrome. OrbitBot loads the driver itself. Without Google Chrome the settings and the panel of the Orbi say "Install Google Chrome". When a login shows a captcha, the Orbi says what you can do in your own browser
- macOS keeps every command of an Orbi from starting apps, controlling them or leaving something behind that runs later. Such a step works only after you allow it on a card, and only for the command on that card. A script to a harmless app such as Music or Calendar gets a normal card that you can keep with "Always allow"
- Clicks and inputs that run together type only into apps OrbitBot knows; for any other app a card comes first
- While you pay in your browser, an Orbi cannot start a second order or change the price
- In a group, a name at the start of a sentence counts like an `@`: "Orbi: … Milo: …" or "Milo, …" goes to these Orbis. Who needs the result of another waits for it and then answers
- An Orbi can take things out of the cart and change how many
- An order that ended unclear has a button "Yes, it was paid" on its card. It pays nothing, it only records it
- The licence texts of all parts are in [THIRD-PARTY-NOTICES](../THIRD-PARTY-NOTICES), in the app and in the server packages
- New pages: [Privacy](../PRIVACY.md) and [Support](../.github/SUPPORT.md). The [tour](tour.md) follows one group request from a handoff to a file you download

### Changed

- "Proactive" no longer wakes your main Orbi every two hours. The server looks for an occasion by itself (an open question, stalled work, a late order, a failed routine, an appointment, new mail) and only then asks or reminds you, four times a day at most, never at night and never twice about the same thing unless it changed. It only looks and asks then, in every approval mode, also through other Orbis, routines or your Mac: it acts when you say so. If you had switched it off, it stays off
- After a proactive reminder the server no longer tells the Orbi to finish the work, which was a turn with every right. What you write during such a reminder gets a turn of its own
- Claude Code: "Account" and "API key" are two equal choices in setup and settings. With "Account", Claude Code signs in, stores and renews its login itself; OrbitBot no longer reads, copies, stores or renews a token of it (directly on this Mac it saves the one-year token of `claude setup-token`, see [ADR 38](adr/0038-straight-on-the-mac.md)). A token stored before keeps working until you sign in again or sign out
- At the end of a usage limit the Orbi goes on by itself, with Codex within about two minutes, directly on this Mac right after the Mac wakes up
- Antigravity signs in with a Google account only. Its program ignores a stored API key
- Chat, sidebar, cards and menus have new neutral colours and measures, and product rows use the width of the chat
- The language is a menu with a search and "Follow system"; narrow windows and phones keep everything readable and large enough to tap
- The browser of an Orbi on the server closes two hours after its work. An open handoff, pay card or live screen keeps it
- The daily program update waits while an Orbi works or a handoff is open. Orbis that have rested for a day keep no old versions of the programs on the disk
- Free storage and port 7420 are checked first. Downloads try again and have a time limit, a step that fails starts over twice by itself, and a setup that was cut off goes on after a restart, at most three times. After that the app names the reason in your language and what to do, and "Try again" starts the setup again
- The bar moves inside a long download, and when nothing new comes for a minute the page says that it still loads and how long that can take. Without internet the app says so and goes on by itself once it is back
- A message you write while the computer of the Orbis is still being built waits for it, also through a restart of the server, and the answer comes by itself. Check-ins, routines and greetings start only once the server is set up
- Programs show "Loading …" with the progress and then offer the sign-in. Claude Code can be used while Codex still loads
- From the Mac: a new server and the VM take the time zone of your Mac, and the app's key gets a line of its own in `authorized_keys`. Connecting to a server that was set up again, that your Mac does not know yet or that wants a new root password explains what to do
- Updating a server from the app keeps the account OrbitBot was installed with. On a full disk it stops before it changes anything and says how much space is missing. Without root it says that you can also update on the server itself
- What you bought leaves the cart as soon as the order is paid, also for orders paid before; other shops and things added later stay. Another number means another article: a 10000 mAh power bank leaves the 1000 mAh one in the cart
- Saved cards keep only number, holder and expiry. The security code is typed in at every payment. The server ignores codes that older versions saved, but does not remove them from old records and backups by itself
- The result of a routine arrives also when the Orbi forgets to send it and only writes it at the end of its work. The same goes for answers of other Orbis, reminders of an open job, and work after a card or a payment. "Nothing new" stays silent; a failure (a login, a payment, an outage) always counts as news
- A long message (a pasted mail) reaches the Orbi whole. A text that is too long for a program is cut with a note where the rest is, and one over 100,000 characters is refused with a sentence
- A message an Orbi sends in the browser, for example in WhatsApp Web, gets a card with Yes and No. When a connected service breaks off in the middle of sending or paying, the Orbi learns that it may have gone through and does not simply do it again
- Cards, their details, notifications and errors are in English when the app is, and macOS asks for access in English or German
- The Mac app: "Download" saves the file in your Downloads folder and shows it in Finder, and the settings show the address of your server or "On this Mac"
- More commands get their card: with an option in front (`kubectl -n prod delete`), in `ksh`, `fish`, `sshpass` and `parallel`, deletions in Redis, MongoDB, Python and Node, and a Telegram message sent by its address alone
- "Ask first" for one action of a plugin also holds for reading the calendar and for actions with access keys
- Only you add an MCP server that runs a command on the server, in the settings. An Orbi cannot read keys that stand in the address or the arguments of your own MCP servers, nor the raw connection data of plugin accounts. When you remove or rename a server, its access key stays closed to Orbis, and the dialog says that the key is still in the vault
- On the Mac: while OrbitBot's window is on the screen, an Orbi clicks and drags only in a window or browser tab it names, so it cannot reach the buttons of its own approval card. It never types into Terminal, iTerm, Ghostty and the like, and typing without naming the window is refused. Return in WhatsApp, Slack, Telegram, Messages and other chat apps asks before it sends; in Mail only the shortcuts that send do
- An Orbi that reads or copies login details on your Mac (SSH keys, saved logins of programs, `.env` files) asks first, like for the keychain, unless you asked to see them. Programs that only use their login (`ssh`, `git push`, `docker compose`) run without a card. `curl -K .env` and `ftp -u … .env` ask too
- A command an Orbi runs with one of your saved keys (`botctl secret run`) gets the same card as without the key
- Deletions inside a container or piped into a database client, erasing a whole disk, a script an Orbi writes and starts in the same command, and a command typed into Terminal through AppleScript get their card. So do publishing through `pnpm`, `yarn`, `uv` or `poetry`, and comments, reviews with a text and public repositories through `gh` (an approval without a text gets no card)
- A command written in an unusual way gets the same card as the usual one: lists in braces (`{rm,-rf,x}`), `$'…'`, a command hidden in the index of a list (`test -v 'a[$(…)]'`) and every way to redirect into a file
- Connected services ask when a file, repository or video becomes public, when a database tool drops or empties a table, and when an event invites guests (that is a message in your name, so it is a draft first)
- An approval card names what the action hits: the repository, file or recipient of a connected service, the folder of a command on your Mac. A card that waits since before a restart is taken up again only by exactly the same action
- A yes counts for exactly what the card names. A click or key on the Mac never takes up an older card; a yes to another Orbi's request holds only for its folder, command and arguments, and the card shows them. A folder behind a link is shown as the real one, and no field of a card shows passwords or tokens
- Login details (a `.env` file, keys, their values in a text) leave the computer only with a card that says which file goes where, in Ask and Auto, wherever the Orbi works. Naming the address in your request is no approval
- A card for deleting or publishing through a plugin shows target, title and text; a card for sending shows what a here-document writes. Login details stay covered
- A card for sending or publishing shows the whole command with the text that goes out, on the server and on the Mac alike, and says when a long one is cut. When it names only an address, the Orbi's reason stands right below it
- A card for a payment by a connected app says to whom, how much in which currency and what for. When the app names no currency, the amount says so
- A saved website password never goes to a command an Orbi runs, and an Orbi that rewrites a note cannot write "••••••" over a password or a date it only sees hidden

### Fixed

- Mac app: a click on a notification opens the chat it is about
- A finished Auftrag brings one notification, not the answer and "Task finished" on top
- A notification is one plain line without Markdown, and a reply that is only files names them
- No notification for an old message that only changed (its steps, a card answered on another device) or for how a group shares out work
- Mac app: a notification switch changed on another device counts after a lost connection
- Replies and cards that arrived while the connection was lost (sleep, a restarted tunnel) are announced once it is back
- A mail draft says from which of your mailboxes it goes out ("From"), and it goes out from that one only. With several mailboxes and none named, an Orbi no longer picks one by itself; a routine then leaves you the mail as a draft, so none gets lost unnoticed
- When an Orbi sends a mail by itself, its waiting draft of the same mail closes, so it cannot go out twice
- A mail routine whose mailbox is gone never reads another one of your mailboxes instead, and says so when you connected another address
- "Clear chat" also deletes the session files the AI programs keep of this chat, its work log and its decided approvals. Open approvals now stay with their card, orders as before. Deleting a group does the same. On a computer over SSH the session files stay, because the programs share them with your own. The question before it and [Privacy](../PRIVACY.md) say what goes and what stays
- An Orbi can no longer move the Brain folder to another place through the settings; only you choose it on the Mac
- A new skill that an Orbi saves while it works for another Orbi asks you with a card first, because every Orbi reads it
- Deleting an Orbi also deletes the screenshots and addresses of what you were showing it
- Searching in long chats, deleting a large folder and the daily tidying no longer hold up the Orbis and the live view, and many old approvals no longer slow the server down
- Groups: "all appointments" or "every day" in a message no longer makes every member answer; only words to the members do ("each of you", "alle bitte")
- Groups: a result an Orbi writes after "I'll have a look" always reaches the chat, and such an announcement no longer counts as the answer for the others
- Groups: when nobody answers, a second member is asked, and then the group tells you so instead of staying silent. The coordinator no longer has to repeat a result that is already there
- A routine really tries before it says that it could not get anything: it gets the instructions for weather and appointments like a chat does, does not trust the refusal of an earlier run, and is asked once more when it gave up without using anything. A routine that only reminds you says so and does not go shopping or open the calendar
- Without a calendar plugin an Orbi reads the calendar on the connected Mac, then its browser, before it says no. It no longer asks you to type your appointments. A failed weather request is tried again
- A one-time reminder can be moved to another time in the chat (`botctl routine update <id> --at`)
- Asked how to make or change a routine yourself, an Orbi explains the form in the app instead of saying that there is none
- Changing only the effort of a routine (`--effort`) keeps its own model and program
- A deleted routine does not run any more, also when "Run now" or a webhook had already put it in the queue
- Looks of a check script that found nothing no longer fill what an Orbi reads back of its chat, and are deleted after a day. Old steps go every day, not only when the server starts
- A mail that came in at the moment the server stopped is read again after the start instead of being lost
- "Jeden Freitagabend um 8 Uhr" means 8 pm, "um 12 Uhr nachts" the next midnight, and "jedes Wochenende" Saturday and Sunday. For a repetition the routine form cannot show (hourly, every other week) it says so and leads into the chat
- "Back" in the draft of a routine keeps its model, when it reports and the Orbis it hands on to; they also go along into the chat
- A card with several steps says "Allow all 3", so it is not mistaken for the mode "Allow everything". Under the greeting of a new Orbi stands a small first task instead of "Introduce yourself"
- "Could not get anything" next to the word for silence is told instead of swallowed
- Stop in the chat also ends the command an Orbi is running on your Mac; before, it went on for up to ten minutes
- An Orbi that waits for your Mac goes on when the Mac comes back after a night. The wait lasts a day instead of six hours, and the chat says when it ends
- An Orbi also waits when the Mac goes away while a card is open or in the middle of several steps, and it no longer promises to go on when it will not
- After Stop the Mac no longer wakes an Orbi for the stopped job, also when a step on the Mac was still on its way
- A paused Mac counts as away: the panel says "Mac access is paused", and the Orbis go on once you switch it on again
- When the connection to the Mac breaks during a command, the Orbi hears that it may have worked and looks before it repeats it
- Mac app: without a network at the start it keeps trying to connect by itself
- Mac app: "Change server" and "Sign out" work while the server is out of reach, and a reload then no longer opens a dead page in the browser
- Mac app: slow connections with a long way to the server work, and after a sleep or a change of the network the app connects again sooner
- Mac app: a short shortage of open files no longer cuts the Orbis off from the Mac until the next start
- Settings show whether Orbis may use your calendar, contacts and reminders, with a button to allow it, and lead to the switches for controlling apps. When macOS refuses, the Orbi names this way
- A reply can be sent after you connected its mailbox again; before, "Send" failed every time
- A reply to a contact form (Gmail) goes to the address the sender wants answers at, not to "noreply"
- When the mail service breaks off with an error while sending, the card says "Unclear whether it was sent" instead of "Try again", and the note stays when you change the files
- Several drafts with different files to the same person all stay, not only the last one; the Orbi learns when a new draft replaces an older one
- A file of yours that an Orbi only renames for you arrives. Before, the chat said "Here it is" without the file
- "Ask first" for a whole kind of step (such as sending messages) no longer brings a card for reading mails and other plugin calls of another kind
- An Orbi that opens an issue, writes a review or invites somebody on GitHub through the plugin asks first, as with the command line, and so does a LinkedIn share. Reading a Teams message or looking up a post no longer looks like sending one
- What an Orbi notes about you stays under its heading when two write at the same time, and imported facts get a section of their own
- An open approval card and the job that waits for it are one reminder, no longer two
- A mail that may be out already asks before you send it again, and discarding it no longer claims that it was not sent. Text you type into a draft is saved by itself, so a new version of the Orbi does not take it away
- A file on an open draft card can be looked at before you send it. Files you attached are still there after a reload, and more than 20 files or a folder with more than 1000 are refused before anything goes missing
- The Mac app also notifies you about a card to pay and a card to connect an account
- A mail routine says when its mailbox does not answer, disconnecting a mailbox names the routines that read it, and several routines of one lost mailbox ask for one sign-in only
- If you write that you want to be asked first ("frag mich vorher", "erst nach meiner Freigabe", "wait for my ok"), your order no longer counts as the yes: each sensitive action brings its card, except with "Alles erlauben".
- Two uploads of text files fit on one batch card, with address, file name and content.
- The result of an Orbi in a chain of a routine no longer stands twice in its chat when its last words only tell what it sent
- Pause and resume while an Orbi answers in a group and has older work waiting: both go on. Before, the two gave way to each other without end, and two such Orbis kept all the others from answering
- Group chats show every finished answer. The server no longer asks an Orbi whose job your newest message was, which made small models drop their result; it asks once, and only when another Orbi just answered the same. What an answer to several messages leaves out is looked after, "Zora does the schedule, Pino the shopping list" gives each its part, and after a stop nobody goes on with the stopped work
- When a routine hands on to another Orbi, that Orbi gets everything the first one wrote and sent in the run, no longer only its last word ("Done."), and says what is missing instead of making it up
- When the check script of a routine fails, you get one message, after the third failure and with the reason in plain words ("The page does not answer"). Its Orbi looks itself in the meantime and writes only what you wanted to know; it no longer tells the same failure in its own words
- A program name with a gap in it (`/bin/r?`, `rm${x}`), a command in a `trap`, in `awk`, Perl or Ruby and behind zsh's `repeat` get the usual card. A text about a command (`git commit -m '… `rm -rf dist` …'`) no longer asks because a list with a variable stands beside it
- Approval cards: a zip or tar file with an `.env` in it no longer leaves without the login card, also when you asked for the folder to be sent. An archive nobody can look into says so on a normal card
- Approval cards: an `.env` deep inside a folder (`shop/apps/web/config/.env`) is found, too, when an Orbi sends the folder or packs and sends it in one command
- Approval cards: a file that an Orbi uploads with its own code instead of `curl` asks, too
- Straight on a Mac, a check script of a routine leaves no process behind, also after an abort, a timeout or a restart of the server. What a command started (a test server) runs on, as in a container, until the Orbi is paused, stopped or deleted or OrbitBot quits
- A server with a sandbox image from before this release no longer tells its Orbis the new routine and cart commands, which the old `botctl` dropped without a word; the Orbi says it works after the update
- Straight on a Mac, a data folder reached over a link no longer ends in "I am signed out", and a folder path that is too long is named instead of "try again in a minute"
- When the server takes its time at the start, the window shows a turning ring instead of staying empty
- The "Today" chip stands above the first line of its day, also above a routine line, never below it
- After a menu entry such as "New in 0.5.12", closing its window puts the keyboard focus back on the button that opened the menu
- A call to Telegram, the weather, Google Maps and the like that carries your own key and another everyday value (a chat, a place) no longer shows the card "Sends login details"
- A late "Allow" on an Orbi's own question counts once, not a second time for the same sentence
- The update no longer starts with too little room: the estimate counts the build's own states, the build cache stays (up to 6 GB) only while there is plenty of room, stopped computers of older images are removed, a failed update leaves the server ready while the old image runs, and the settings no longer say "0 GB free" for an unknown room
- The line "Routine started" names a routine whole, also with a time such as 7:45 in it; a long mail subject ends in "…" and a long Orbi name no longer gets cut in the panel
- In "Auto" the card "Sends login details" also comes when the whole `.env` hides in an address, a commit message or a database command (`git clone`, `open`, `\copy`), when a key named after its service (`$GITHUB_TOKEN`) goes to another one, and when a Telegram bot gets a new webhook address
- `rsync --exclude .env` no longer says it reads login details; "Show me the .env, the port is wrong" brings no card, "Do not load the key" takes the request back, and naming one folder does not open the `.env` of your home folder
- Group chats no longer lose questions and jobs: after several messages in a row or during a pause, a member also gets what it was asked before and nobody answered, what is still unanswered is collected by one member, once, and the same small question is no longer answered twice
- A message that arrived right while a chat was opening is no longer missing until the next reload
- The account button and the plugin button at the foot of the sidebar no longer sit in the corner: they stand on the columns of the chat rows with more space below
- A jump to a search hit or a quote no longer says "That message is gone" when the connection is slow or was just rebuilt, and "Load older messages" no longer comes to nothing then
- A chat chosen in the search or with ⌘1 to ⌘9 comes to the front of the open settings, a new Orbi, group or routine started there too, and Escape closes the search over them first
- The settings follow what another window changed while the connection was down
- An Orbi no longer answers your own message with the bare word "STILL", which it only uses inside when a routine has nothing to report: it is asked once more and answers in its own words
- A click in the list of routines counts while an Orbi works, and the list no longer blinks when the connection comes back
- The pay card says that a card has expired or that a saved card or address is gone, instead of "The card details are not right"
- German screens show the server's own clear sentence again where it has one: a program that is not installed, an account key in the place of an API key, no room for dictation
- The secure card in the chat takes a login or an address only when it is complete, and says so when it was already filled in another window or the name is taken in the vault
- Deleting an Orbi says when the server's disk is full, and "Open with" speaks English on an English Mac app
- After you sign in from the card in the chat, the order that failed for it runs again; the card names the program that really failed and says when Google still wants the account verified
- When a model is gone, the card offers "Try again" beside "Choose model"
- A new sign-in or key ends the wait for the usage limit of the account before, and the line about it says that it goes on now
- A dictation that could not be turned into text is no longer lost: the recording stays with "Try again" and "Discard", and a missing or busy microphone is called that
- The search shows the newest messages first and offers more of them, finds signs and other scripts, and still shows the routines of the other Orbis when one list fails
- Switching notifications on asks macOS for them, and the settings say when macOS does not let them through, until it does
- No notification for a message you already read or for an interim word of an Orbi at work; the sound also comes for cards and in groups
- In the vault an optional value that is not shown, such as the authenticator key, can be removed
- The cost chart shows every day after a clock change, a folder with one file says so in the singular, and a short break of the connection no longer counts as a failed installation of dictation
- The menu of a message (right-click) no longer closes by itself when something new arrives in the chat
- "Carry on" after a stop now continues the stopped job instead of asking which one you mean
- A question in another language while an Orbi works no longer changes the language of the result you were waiting for
- In a group, members that were busy no longer all answer the same questions: none of them is told to answer first any more
- "Try again" shows only where it can run the work again: on the newest error, while the Orbi is free, and not on a job another Orbi asked for
- After "Stop" the app no longer keeps showing that the Orbi works, with the model locked, until you reload the page
- Several messages in a row or during a pause are all answered: the Orbi hears which of them you got no answer to, and no further final answer deletes the answer to another one, also with three or more messages
- A money sign behind a bold amount no longer disappears, a quiz goes through without an odd extra sentence, and "Try again" leaves once it was used
- An interruption note now asks for an answer in the language of your new message
- Groups: what you asked one Orbi never goes to another, a message picked up again later lets no card be skipped, and "Stop" or "not after all" drops the older one
- An Orbi that worked for another Orbi still knows the task after a restart or a late answer to its card and brings you the result. Taking over its screen only pauses that work, and closing the live screen gives the control back
- Deleting an Orbi keeps the files you sent to a group; the next member takes them over. Deleting an Orbi or a group ends its open plan, and a group goes on when the member it waited for is deleted
- Mail routines: after an outage newsletters do not push out the mail the routine waits for
- A chat that has been open for days stays fast: a new message or a step of an Orbi draws only its own row, and an open chat keeps its latest messages; "Load older messages" brings the rest back
- After a restart or a limit an Orbi goes on with the request that was cut off, not with an older one
- What you opened or signed in to on the live screen stays open through check-ins, routines and the daily program update
- After the greeting a new Orbi is back on your chosen or the standard model, also in chats that were already stuck on the small one
- A running chat learns what you changed: name, job, team, skills, memory and your own instructions
- A second message or a typed "stop" while an Orbi waits for its turn no longer costs its place or gets lost
- Answers no longer wait for Claude Code's login check, a late greeting is left out, a short sentence no longer comes twice, "in 4 minutes" counts from when you wrote, and the usage limit line names the waiting routine
- After a restart, "Allow" tapped before the Orbi asked again no longer brings the same question a second time
- Orbis save a skill when you ask, make real PDFs on a server, and in "Auto" no longer hear two different rules about drafts
- "Clear the chat" keeps the card of an order that is still open or unclear, so "Yes, it was paid" stays
- While an e-mail is being sent, other drafts can be sent, edited and discarded, and the server keeps answering
- A card for several approvals that you allowed keeps reading "Allowed" after your next message, not "No longer valid"
- The job named after a late yes is what you wrote yourself, not what one Orbi wrote to the other
- "Put all three on one card" or a shop you only mention no longer makes the Orbi be asked for a map or products card
- An approval that a restart caught before its card reached the chat no longer stays open unseen
- "Deny" stays usable after choosing an answer on a card for several approvals
- An empty or too large attachment says why in whole, hotel prices on the map are no longer cut off, and the card for several approvals is spaced like the other cards
- A sent file of many quotes no longer stalls the server while its card is made
- A file named with `..` behind a folder is listed as not shown, and passwords in netrc, pgpass, CSV and XML files are covered
- A folder with an `.env` that goes out as a whole (`scp -r`, `rsync`, `aws s3 sync`, a sent archive, a forced `git add` with a push, a web server for everybody) asks with the login card
- An `.env` handed whole to a program OrbitBot does not know (`mosquitto_pub`, `redis-cli`, `npx vercel env add`, `kubectl create secret`, code that sends all variables) asks with the login card, also in "Auto"; signing in with one value stays free
- A card for several approvals holds everything it was asked for, also what your message already named; an item it cannot hold is answered with what to do
- Asking to upload a file to an address counts like asking to send it there ("the last upload" does not). Your own API key sent to its own service (Google, OpenWeather, Tavily, Telegram) goes without a card, as long as the call holds no other variable
- "The server does not start" or a word like "Dev/Test" behind a request to show a file brings no card
- Fewer needless card reminders: looking for your own phone, a sunset, code work or emptying the cart start none
- A product card names the shop, not its advert
- A card never shows a variable or a forced push as if that were the target
- An open card says that only its buttons count, and the Orbi hears that your message closed it. Its buttons stay in sight after you open the details, and the chat says it waits for you
- A draft that nothing can send says so right away; after allowing a request between Orbis you read that nothing ran yet, with the job to send to that Orbi
- Cards for several approvals, "Auto" and "Allow everything": the Orbis no longer announce cards that will not come or ask twice for free text; an automatic check that fails leaves a line in the work log
- Orbis check prices and opening hours on the provider's page, and their commits carry no Claude line. A finished order or a word part no longer counts as a card wish
- A yes to deleting a folder covers only that folder: after "delete ~/Documents/old", `rm -rf ~/Documents` asks again
- A file you attached to a draft goes out only as you attached it; when it was changed since, nothing is sent
- After a slow yes to a card about the Mac the Orbi looks for the button again; when the window shows something else, nothing is clicked
- "Start the app without reading the .env" is no longer taken as a request to read it. Listing the names in an `.env` file with `cut` or `sed` asks first, because a private key in it would be printed
- Hiding a password on a card hides only the password: every other command in the same line stays readable. A saved password with blanks and signs such as & is covered too when it stands in quotes
- Only a plain request such as "Show me my .env" lets an Orbi read login details without a card, and it never covers sending them to another computer. A "no" in a sentence of its own takes the request back, and a request for the `.env` of a folder you name does not cover one of another folder
- When a command sends a file, the card shows what stands in it, or says openly that it does not. A file that changes while the card is open gets a new card
- Counting the size of a `.env` file (`wc -c .env`) no longer asks
- A card for a click or key on the Mac that nobody answers in time says that it ran out, and nothing is clicked later
- Paying in the Orbi's browser: a checkout in another currency than the order gets no card typed in, and a card you typed is saved only when the payment went through or is unclear
- A card you typed on the live screen is emptied from the checkout before the Orbi goes on, also when you give the screen back early, the time runs out or OrbitBot restarts
- A mail or message the service refused is not shown as sent; the draft can be sent again. When the connection breaks while it is being sent, the draft says that it is unclear whether it went out
- A draft that did not go out says on its card what helps, for example to connect Gmail or Outlook first
- "Needs you" stays in the sidebar while a card is open, and "Stop" stays while the Orbi goes on working
- Two pay cards on a server: the second waits until the first payment is finished, so it no longer takes the shop's or the bank's page away from it. It also waits while you show the Orbi something on the live screen, so your card is never in those pictures. An order whose payment broke off before the click closes by itself
- When an Orbi prepares the same purchase again (two packs instead of one), the older pay card closes, so nothing is paid twice
- "Stop" or "Resume" in the middle of a payment no longer lets the Orbi onto the checkout with your card. A stop before the server clicks ends the payment, and otherwise the chat says that the checkout is still open
- When the bank still waits after you tapped "Done", you get the buttons again instead of an order that ends as unclear
- After "Stop" an Orbi no longer reminds you of the work you stopped
- "Stop" also closes the open approval cards of the stopped work and ends a lesson on the live screen, so nothing starts it again later. A restart in the middle of a lesson says that the recording is gone, and deleting an Orbi deletes its screenshots at once
- An order that comes in several parcels counts as delivered only when all of them are there, and a shipping mail read late does not open it again. Its card names the carrier also when the Orbi entered the number later, and after 30 days without a delivery the Orbi says that it no longer follows the parcel
- Quick taps on + and − of the cart card in the chat all count, and "Yes, it was paid" also changes a pay card far up in the chat
- Pay card: after you pick a card or an address with the keyboard, the next Enter no longer cancels the order
- An open approval card is no success any more: the Orbi hears that nothing happened yet
- After a restart an open card is not asked twice, and nothing under it tells you to send your request again
- A new routine draft keeps a named date ("on Monday", "31 December", "in two weeks") as one run on that day, repeats only when the words say so, and leaves what it cannot read open
- Clearer words when deleting your only Orbi, on the card form, after a failed dictation install, and one notice when the plugins cannot be reached
- A new price watch says what it watches: article, shop, today's price and the limit, written by the server. When the page you named is refused, the Orbi asks before it takes another offer
- A late answer to your own tap no longer brings back what was taken out of the cart meanwhile
- An Orbi that leaves its copy of `USER.md` empty by mistake no longer deletes what all Orbis know about you
- Deleting an Orbi warns when one of its orders is still open or unclear
- A deletion at a web address shows the reason without a click
- A price watch is only promised for a page the server can read; a shop that says no is named as that
- A new parcel no longer reads as if the carrier had been asked; train searches cover the whole time asked for or say they show a selection
- Places no longer show "open" on a holiday the source closes, and mountain weather no longer shows the temperature of the valley
- "Tell me when it gets cheaper" no longer reports a hit at today's price; a limit already reached is said at once
- Oven and washing temperatures no longer count as a weather question
- The chat names the reason when a program cannot go on: a login that was revoked, credit of your own API key that is used up, or a model your account cannot use, with the button to choose another one. A sign-in that cannot be checked right now says so. This also covers the credits and the spending cap of a ChatGPT workspace and the extra credits of a Claude account; when Claude Code says when those come back, the Orbi waits and goes on by itself
- A mail can no longer make an Orbi read OrbitBot's own instructions as part of the mail's text
- "Delete everything except X", "keep X" and "I still need X" do not cover X. A folder of the same name somewhere else, and the folder something is deleted from, ask too; the same goes for who gets a mail
- A command in a folder that is a link is also judged by where the link leads
- A price watch says in the chat when it cannot read the price or the stock it waits for on the page, or when the page does not answer twice. It reads shops that list their variants, names the currency of the shop, and one that has ended cannot be switched on again
- A full disk does not empty the shared notes about you or stop the server, and an Orbi hears when its message could not be saved
- What another Orbi noted about you and changes to your own instructions reach Orbis on Codex in a running chat, too
- An Orbi that lists the routines of all Orbis now really gets them all. A switch or a word too many in its tool is an error instead of being dropped without a word
- Orbis see all tools of a large app such as GitHub, Outlook or Gmail, and your own MCP servers with a web address work also when they run on the official TypeScript SDK
- The search in your notes folder finds the current note and not its old backups, finds file names with umlauts however the Mac wrote them, and also reads folders with a note in an old encoding
- Taking over what another assistant knows does not replace the notes about you when their file cannot be read
- The vault no longer accepts a website address or authenticator key that cannot work; saved entries stay as they are
- When an Orbi cannot answer because Docker is off, the work computer is off or there is no internet, the chat says so instead of "try again in a minute"
- The daily update of the programs can no longer fill the server's disk and silence every Orbi: the room is checked first, OrbitBot's own leftovers go, else the update waits and the settings say so; a new computer image comes into use only once it is built and starts, the one before stays to go back to; a computer that fails on a full disk says that
- Quitting the Mac app stops the command an Orbi is running, gives it time to clean up and shuts the private VM down; opening the app again waits for that end, and a stopped VM is started again on reconnect
- "Change server …" in the menu asks first, and the login of the server before is no longer sent to the next one
- The VM way works again after the app folder was deleted, shows how far its downloads are and no longer waits forever for Lima
- "Remove OrbitBot" also deletes pasted server keys from the keychain, and closes the connection before it deletes the VM
- The signed Mac app has the hardened runtime
- A server setup no longer fails for good after an install was cut off
- What an answer started ends with it. An Orbi can move files to the Trash also on macOS 13 and 14, which have no `trash` command
- The server and the setup page answer also while Docker is slow. A new image build first removes what a cut-off build of OrbitBot left behind; images and containers of other programs are never touched
- Uninstalling the server also removes what an interrupted upload or setup left behind
- English shows "Working on your Mac", emails skipped by a mail routine and why a handoff between Orbis ended
- The same thing has one name: tasks, emails, "Your MCP servers", "Befehl" in German
- "Delete the work computer" keeps the files sent in your chats and groups
- A double click or a held Enter goes one step only and no longer answers the next question or presses a button that just appeared
- On narrow windows the header of a conversation between two Orbis is no longer covered
- Umlauts in a CSV file from Excel are read correctly in the preview, a picture the browser cannot show (HEIC) appears as a file with its name, and a folder with a part that cannot be read is attached without that part, and the chat says so
- The Enter that ends an input method (Japanese, Chinese, Korean) does not send the message, and routines can be saved in browsers that still use the old name of a time zone
- Keyboard: a switch in the settings or of a routine keeps the focus, and closing the panel leads back to the button that opened it
- Keyboard: the list behind `@` scrolls along with the arrow keys and tells a screen reader the chosen row
- Keyboard: in a low window the focused control of a dialog no longer hides behind its buttons
- A skill shows its name as you typed it, with umlauts and punctuation
- On a narrow screen "Reset settings" has room and the window bar no longer covers the settings
- An update of the server with little room no longer builds speech input anew and fills the disk with it: the one in use stays. The settings always learn that the programs wait for room, also when speech input fails or the setup is cut off
- After two updates in a short time the Orbis no longer fall back to older versions of their programs
- An update of a server or of the VM copies the database, the programs and the prompts first and keeps the newest three copies. When the new version does not start, the version before comes back with its database by itself. It stops before it changes anything when there is no room for that ([Update](install.md#update))
- "Try again" works also when a server went down right in the middle of an update
- A second installation waits until the one that runs on the server is through. When the disk fills up during an update, the version before runs on and the message says so; older copies make room for the next update
- The installer reads `DATA_DIR` and `HOST` from the settings, and the prepared Caddy file has the port of `PORT`
- Right after an update the daily program refresh waits for the setup of the server instead of building the same image next to it. **Install missing programs** and the dictation install say so meanwhile
