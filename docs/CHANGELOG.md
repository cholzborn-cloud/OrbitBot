# Changelog

Older entries were written in a private repository and name some files that are not in this one.

## [Unreleased]

## [0.5.12] - 2026-12-23

The first public version.

- Own computer on this Mac: a broken download of Ubuntu goes on by itself (three more tries) instead of ending the setup with "not responding"; the setup shows how much is loaded
- New: OrbitBot directly on this Mac, without a server and without the 30 GB of a VM. It needs Apple silicon and about 3 GB; tested on macOS 27 only. The server comes with the app, and macOS locks each Orbi into its own folder. Missing there: watching live and showing a task, paying by OrbitBot, Cursor and Antigravity, dictation, 1Password and plugins that start a program. It protects less than a server of its own or the VM ([Install](install.md#directly-on-this-mac))
- Orbis directly on the Mac use websites: with your Google Chrome, without a window and with logins of their own, apart from your Chrome. OrbitBot loads the driver itself. Without Google Chrome the settings and the panel of the Orbi say "Install Google Chrome"
- Orbis that work directly on the Mac get their own instructions: macOS commands, no screen, no Linux paths. The instructions on a server and in the VM stay the same
- Directly on this Mac, macOS keeps every command of an Orbi from starting apps, controlling them or leaving something behind that runs later. Such a step works only after you allow it on a card, and only for the command on that card. A script to a harmless app such as Music or Calendar gets a normal card that you can keep with "Always allow"
- Directly on this Mac, clicks and inputs that run together type only into apps OrbitBot knows; for any other app a card comes first
- Directly on this Mac, an Orbi cannot start a second order or change the price while you are paying in your browser
- Directly on this Mac, what an answer started ends with it, and looking up the models of a program no longer uses the folder of an Orbi
- A command that is refused because the Orbi gave no reason tells it the one way to the card. Before, some Orbis asked with a card of their own, and the command stayed refused after your yes
- An Orbi may write about OrbitBot's own address in a message, a question or a plan; the message was refused before
- Approval cards, their details, cards for several approvals and the notifications say in English what they do; many sentences were German
- Security: an Orbi can no longer add an MCP server that runs a command on the server, outside its container. Only you add those, in the settings
- Security: serde_json 1.0.157; before, a web page an Orbi opened could stop the server (RUSTSEC-2026-0650)
- Security: a saved website password never goes to a command an Orbi runs
- Saved cards keep only number, holder and expiry. The security code is typed in at every payment. The server ignores codes that older versions saved, but does not remove them from old records and backups by itself
- Claude Code: "Account" and "API key" are two equal choices in setup and settings. With "Account", Claude Code signs in, stores and renews its login itself; OrbitBot no longer reads, copies, stores or renews a token of it (directly on this Mac it saves the one-year token of `claude setup-token`, see ADR 38). A token stored before keeps working until you sign in again or sign out
- Signing in to a program for the first time after "Sign in later" in the setup finishes: the dialog closes and the first Orbi greets and answers; both hung until a restart of the server
- Setting up a server: free storage and port 7420 are checked first, a restart in between no longer stops the setup, a full disk is reported, and the programs are ready before speech input has finished
- The server answers right after its start, also while Docker is slow or still unpacks an image. Before, a second try after an aborted image build waited minutes and every new installation failed
- A new image build first removes what a cut-off build of OrbitBot left behind. Images and containers of other programs are never touched
- The result of a routine arrives also when the Orbi forgets to send it and only writes it at the end of its work. The same goes for answers of other Orbis, reminders of an open job, and work after a card or a payment. "Nothing new" stays silent
- Setting up a server: check-ins, routines and greetings start only once the server is set up. Before, "The computer I work on cannot be reached" could be the first message. On a server that has worked before, an update or a Docker that does not answer for a moment holds nothing up
- Setting up a server: a message written while the computer of the Orbis is still being built waits for it, also through a restart of the server. The chat says so, and the answer comes by itself. When the setup fails, the chat says that too, and "Try again" there starts the setup again and then everything that waited. Before, the answer was "The computer I work on cannot be reached"
- Setting up a server: a line that drops for a moment no longer ends the setup. Downloads try again and have a time limit, a step that fails starts over twice by itself, and after that the app says what to do instead of showing a line of Docker. The bar also moves while the programs load
- Setting up a server: a setup that was killed in the middle starts again by itself, at most three times; then the app says so and "Try again" works. Before it stayed at "running" for good
- Setting up a server: after a full disk was cleared, another failure is no longer called "disk full" as well
- Setting up a server by hand: when the connection breaks off, the app no longer shows "running" for good, and "Try again" never starts a second setup next to one that still works
- Setting up a server: the bar moves during the download, and without internet the app says so at once and goes on by itself once it is back
- Setting up a server: the bar is visible, it also moves inside a long download, and when nothing new comes for a minute the page says that it still loads and how long that can take
- Setting up a server: after a failure the button is "Try again" and really starts the setup again; before it only looked at the old result
- Setting up a server: when the installation stops, the app names the reason (disk space, a port in use) in your language instead of the last line of the log
- Setup in a narrow browser window: no colour of the first Orbi is cut off at the edge, and the welcome keeps a margin
- Connecting to a server: the form shows only the last error; an old one stayed next to it
- Settings in the Mac app show the address of your server or "On this Mac" instead of the address of the tunnel (`127.0.0.1`)
- Programs: while the server loads a program, setup and settings show "Loading …" with the progress, also when the server started it by itself, and then offer the sign-in without a reload. Claude Code can be used while Codex still loads
- Programs: a sign-in that cannot be checked right now says so. Before it was called expired, also when only Docker did not answer
- Uninstalling the server also removes what an interrupted upload left in `/opt`
- Setting up from the Mac: a server that wants a new root password is explained, and after reinstalling the app it finds the key the old app left in `~/.ssh`
- macOS asks for access in English or German
- A price watch no longer stops at letters that grow in lower case
- An order that a restart interrupted is not lost any more when the server stops a second time while it starts, or cannot write at that moment
- A line break an Orbi wrote out as `\n` no longer stands in the chat when the text also has a colon in front of it or code in backticks. The same now goes for drafts, cards, questions, plans, routines and what one Orbi asks another. Only a break in plain text counts: paths such as `C:\neu\notizen`, patterns, commands, JSON and what stands in quotes stay as they are
- A result an Orbi writes at the end of a routine reaches the chat also when the same text says that there is nothing else new or nothing to do. Before, such a result was dropped. A failure (a login, a payment, an outage) always counts as news
- A check-in that a usage limit, a pause or a missing Mac cut off no longer writes its internal closing text into the chat when it goes on
- Setting up a server by hand, without `--start`: "Try again" in the app also works when the script failed
- Directly on this Mac, the first runs of several Orbis at the same moment no longer fail over a file they all create
- The setup page answers also while the server waits for a Docker that hangs. Before, it could stand still for up to 15 minutes
- An Orbi no longer tries a blocked command first when it uses the Mac: the list of Mac tools leaves out the ones the server refuses and names `botctl mac steps`, which runs several clicks in one call
- Plus, minus and the bin on the cart page no longer leave a line about the cart in the chat
- In a group, a name at the start of a sentence counts like an `@`: "Orbi: … Milo: …" or "Milo, …" goes to these Orbis. Who needs the result of another waits for it and then answers. Before, a finished answer could vanish because the Orbi was asked whether another one fits better
- An answer an Orbi held back in a group for a colleague still comes when nobody else answers
- Work on software no longer counts as a wish for a card: "Installier mit apt das Paket cowsay" is no parcel, a script for the weather no weather report, the flight mode no flight. The Orbi was sent back to work for nothing. The same when a shop could not be reached and there was nothing to show
- The licence texts of all parts are in [THIRD-PARTY-NOTICES](../THIRD-PARTY-NOTICES), in the app and in the server packages
- New pages: [Privacy](../PRIVACY.md) and [Support](../.github/SUPPORT.md). The [tour](tour.md) follows one group request from a handoff to a file you download

## [0.5.11] - 2026-12-22

- The cart is a page of its own: a round button with the number of items above the message field opens the cart in the place of the chat, with one card per shop, plus and minus on every item, "Warenkorb leeren" behind the dots and "Zur Kasse" at the foot
- A product put into the cart flies to that button, and on the product page the button turns into the quantity. The cart line under the product cards is gone
- A cart change the server refuses jumps back and says so; before it stayed on the screen
- Orbis use the Mac faster: several clicks and inputs in one window run as one action (`botctl mac steps`), instead of a look and a thought after each one
- Simple tasks in one window go to a small, fast model (`botctl mac operate`). It has no tools and only proposes steps; when it gets stuck, the Orbi goes on with its own model and knows what is done, open or unclear
- Security: before every step of such a run the server checks the real button on the screen, not what the Orbi says it is for. Sending, buying, deleting, confirming and password fields never run along; they stay single actions with the usual approval
- Notes, Calendar, Reminders, Photos, Messages, Mail, Contacts and System Settings are closed for these runs; an Orbi uses them with single actions and the usual approval. Terminal apps are closed for every action
- A simple task ends sooner when the server itself sees the expected result in the window, and it keeps to the window the small model saw
- An Orbi still knows what it already did on the Mac after an interruption, also in a routine and in work for another Orbi
- Text with `$50` or backticks in double quotes is caught before an Orbi types it on the Mac, like in its messages

## [0.5.10] - 2026-12-22

- An Orbi's message appears at once as a whole; it is no longer written out word by word
- Product cards: the row is wider than a card (three products and the start of the fourth). A tile shows the full name, price, rating, two facts, the shop with its logo and "Empfohlen" on the photo. Every product stands on pure white, no longer on a tinted ground; only a photo of a whole scene stays as it is. The title above the row is gone where the Orbi's message already says it, and the window has one row of small pictures instead of two
- A product opens as a page in the place of the chat, no longer in a window: the picture at the left, name, price, "In den Warenkorb" and "Jetzt kaufen" at the right, below them the seller, the other offers and the details, and the other results at the end. The sidebar stays; the arrow, Escape or a chat in the sidebar lead back
- Sidebar: a click on your name opens a menu with usage, what is new, settings, more (search, knowledge, skills, approvals, vault), your profile and, in the Mac app, signing out of the server. Plugins are the round button beside your name
- Settings, General: the version with its date and what is new in it, and a word when the Mac app has another version than the server
- A new Orbi suggests a figure and a colour no other Orbi has together, also when another Orbi makes it
- "Orbi bearbeiten" no longer shows the approval level; it is chosen in the chat behind the plus, the default in Settings, Approvals
- The card before something is deleted for good names it in its title ("Löscht „a.txt“ und „b.txt“ endgültig"), read from what the server found in the command; full paths are under Details, one per line
- The result of a job stands below the card it waited for, no longer above it

## [0.5.9] - 2026-12-22

- The Mac app shows its window and connects also when macOS draws nothing for it yet (opened at login or behind a full-screen app); it stayed invisible and without a connection before
- Settings and dialogs: the approval level shows the chosen one while it saves, a failed save says why even after closing, the busy ring turns with reduced motion, and keyboard focus stays over a repaint
- The product window keeps the saving when you go back to the first shop, the "needs you" dot stays for an open purchase limit, and the Mac app no longer changes colour at start
- A routine that your message interrupted no longer buys a second time without a pay card when it goes on
- A job that was paused, interrupted or held by a usage limit goes on after a server restart instead of starting anew: nothing of the request waives a card in it, so a message is not sent twice unasked
- An approval list asked again after your decision returns that decision instead of a second card; what you unticked stays refused
- A batch card in an Orbi's own chat closes when a follow-up round of a group makes it useless
- Security: deleting an Orbi with `botctl orbi remove` asks on the same card as `botctl app`, by the approval mode
- Security: a saved login goes to another site by itself only when the saved address itself redirects there; an address the Orbi names on the same site that redirects elsewhere gets the card
- Security: the socket of the Orbi containers refuses every path outside `/api/orbi/` before it compares a password
- Security: private data you took off a card with several approvals asks again, even when your message had asked for it
- Mode "Nachfragen": the Orbi's instructions say that all nine reasons need a yes, also for steps the app does not see itself (a click in the browser)
- A result no longer vanishes when the Orbi writes again in a later turn (answer of another Orbi, a decided card, a pause): the new text is its own message
- "approve --all" no longer says that an app action needs no approval; it says that it is not on the batch card
- After "Stopp", an Orbi no longer takes the stopped work up again with your next message, also not after a server restart
- Flight search: opening, waiting and reading the results is one command instead of several steps with fixed pauses (the wait for the flight site itself stays)
- An approval card closed by your next message is no longer reported as "turned down", and a refused action asked again in the same turn gets no second card
- Mode "Auto": the reviewer of work passed to another Orbi sees what you asked for, so tidying another Orbi's chat on your word no longer raises a "private chat" card
- Screen control: opening or reading Contacts, Messages, Mail, Calendar, Reminders, Notes, Photos or Passwords on the Mac asks like reading them by command; other apps as before
- Group chats show result cards too (hotels, flights, places, weather), no longer a text list; product cards stay in the direct chat
- Approval cards of an Orbi that uses the app now say in one plain sentence what happens, with names instead of ids ("Löscht den Orbi Mia"); the technical call is under Details
- Two open windows: showing a chat no longer saves a model, so "This was just changed somewhere else" no longer appears when nothing was changed. An Orbi without a model shows the newest one and saves it with your next message
- Model menu: the X that clears the search is the same as everywhere else
- Mac app: the menu bar, the menu at the top right and the dialog before removing OrbitBot are in German or English, like the rest of the app
- The DMG carries the licence texts of the Rust packages in the app and its server
- Chat: after an order with its pay card, the Orbi is no longer told that it showed no card, so no empty extra turn follows
- Pay handoff: the texts name the button "Erledigt" that the card really has. After it, the Orbi also knows it can report that the page still waits for the bank, instead of leaving the order on "paying"
- The open app no longer keeps a processor core busy while nothing happens: the large Orbi in the side panel was redrawn 60 times a second even when it stood still
- Approval modes: every Orbi has one of three, "Nachfragen", "Auto" or "Alles erlauben". They are chosen behind the "+" of the message bar, where "Freigaben" opens them beside the menu; a small word marks the default. "Alles erlauben" stays visible as an open lock beside the "+", and a tap on it opens the three again. The mode is also in "Bearbeiten" of an Orbi
- Settings, "Freigaben": the default for new Orbis on top, then the exceptions that ask in every mode, with the common ones one click away, then the purchase limits. An exception goes without a question, since one click brings it back
- Every menu has the look of the model picker: larger rows, rounder corners, the check at the end of the row, more air between a menu and its submenu. The way from a row to its submenu may cross the rows between, on a phone the submenu covers its menu with a row back, and after a choice in a submenu the focus returns to the button
- One card for several approvals (ADR 34): an Orbi asks for everything a task needs at once, with its questions below. Each action has its own tick and allows exactly that action once; what you untick stays refused. A new message, Stop or "Chat leeren" ends what was not used yet
- Chat: a link whose address holds brackets (as on Wikipedia) is no longer cut off
- Chat: when an Orbi asks another one again without a sentence for you, the internal order no longer appears as its message
- Answers: one card instead of a card plus a second bubble with a file; tables and timetables show in the chat; a changed wish gets the whole result again; fewer questions; in a group not everyone answers the same thing; "near me" without a known place is asked once
- For developers: the step 7 test instance no longer reaches the real Mac
- Look: calmer surfaces in the whole app. Cards and dialogs lie on one quiet grey with a hairline, without boxes in boxes and without lines between rows. All buttons are pills of one family (one main action in the colour of the Orbi, the rest grey, red only for what cannot be undone), every close button is the same round one with a thin cross
- Cards that ask something (question, approval, sign-in, vault, address, payment, mail draft) share one frame, one width and three levels of text. An answered question keeps only the question in grey and the answer; a payment that is over is one short card with its result
- The cards an Orbi answers with are one family with them: the same frame, edges and three levels of text, pictures and maps to the edge of the card, no boxes inside, no lines between rows, no coloured badges. The weather starts with the temperature and spreads its hours over the card, appointments are rows with a thin bar in the colour of their calendar, the way of a parcel is a thin line in the colour of the Orbi, open and closed are words instead of green and red
- A picture of a place or hotel that cannot be loaded leaves a quiet grey tile with its icon, on the card, the map and in the window, instead of the browser's broken picture
- The menu for other map apps looks like every other menu, and the small X in search fields, on attachments and while dictating is the one of the rest of the app
- On a phone the three buttons of an approval stand on one line, a payment's result no longer runs out of its card, and long error texts keep a readable line
- The delivery address in the chat has zip and city on one line and the app's own country list
- Sidebar: Plugins, profile and settings at the foot are two calm rows on the columns of the chat list
- Settings: fewer boxes and sentences, one page head with its action; the vault, plugin and profile dialogs are aligned the same way
- Routines are one list; a routine unfolds and folds without a jump, like the lists of a payment card, and a vault entry that is added or deleted shows where
- Right panel: work computer, Mac and memory are three lines. The live screen shows whose screen it is
- Every Orbi has an approval mode: "Nachfragen" (every risky action asks, all nine reasons), "Auto" (a small reviewer model waves nearly everything through and shows the card only for what is clearly harmful and unwanted) or "Alles erlauben" (no cards). Money always asks, so does a command the server cannot read, and "Vorher fragen bei" rules hold in every mode. An Orbi created by another Orbi is never freer than its creator. New and existing Orbis start with "Auto". In "Auto" and "Alles erlauben" a message goes out without a draft card, also from a routine, except a reply to a mail. Only you can change a mode; what a mode allowed is in the Orbi's work log. API: `approvalMode` on Orbis and in the settings ([ADR 33](adr/0033-approval-modes.md))
- New models in Claude Code: Opus 5.6 (1M) and Sonnet 5.6. "opus" and "sonnet" now mean these. Orbis and groups on Opus 5.5 or Sonnet 5.5 move to 5.6 once and keep their conversation; every other choice stays
- Logins: the Orbi signs in by itself on far more pages: e-mail first and the password on the next (also a slow) page, forms in frames, pop-ups and new tabs, fields without names, "show password" buttons, cookie banners (only the necessary ones are accepted). It reads from the page whether the login worked, says when a code is needed and hands over the screen only for a captcha or a passkey, with name and password filled in where it can. Before, several of these ended as "Angemeldet" although nothing was sent
- Paying: the server fills the card on far more checkouts: split number fields, expiry as one field or two lists, and the card fields of Stripe, Adyen, Mollie and other payment providers. It checks every field before the one click on "Bezahlen", recognises a declined card, and gives you the screen only when the bank or a captcha asks for you
- Card details and passwords are dots on the live screen while the server types them, and the Orbi's browser no longer offers to save cards, addresses or passwords
- Tresor: after a change a card or address never shows its old details as if they were current, also when the server is slow or the details cannot be read
- Live screen: the picture comes back by itself after a restart of the server or the computer, a lost connection or sleep, a computer that stands still is started, and "Selbst steuern" works at once without a new connection. The picture fills its window (it could stay a little too small after opening), and the browser fills the whole screen
- Orbi's computer: umlauts, ß, € and emoji arrive when the Orbi types on its desktop, and capital umlauts when you type there
- Mac app: "Mac-Zugriff pausieren" now stops what is already running, not only new requests
- Mac app: macOS can ask for access to Notes, Mail, Calendar, Reminders and Contacts; before, it refused without a question
- Mac app: "OrbitBot entfernen" no longer deletes the newer SSH key when an older one is already in ~/.ssh
- Mac app: "OrbitBot entfernen" switches "Beim Anmelden öffnen" off, so the app does not come back at the next login
- Mac app: Einstellungen, Neuer Orbi, Suchen and the other menu commands bring a closed or minimized window back
- Mac app: when the server refuses the Mac access, the settings say so
- A refused `mac push` of a larger file says why (exists, paused, Mac full) instead of "Broken pipe"
- A sleeping or offline Mac no longer counts as connected: the menu says so, a Mac command answers "Mac not connected" after a few seconds instead of hanging for minutes, and the Orbi is woken when the Mac is back. An installed server also needs the installer once more, so it drops dead tunnels
- Cart: results shown right after `botctl cart add` get their own message; emptying or showing the cart no longer removes them
- Cart: the same page from another shop now shows that shop with its price, and each variant keeps its quantity; at most 30 different items, said as an error instead of a card that silently stops updating; the total is written like the prices above it in the English app
- Routines: while the Orbi is paused or at its limit at most one run of a schedule waits, and switching the routine off ends it; a restart of 60 to 90 seconds no longer swallows a run; a new time switches a finished one-time routine on again; a one-time routine with a purchase limit may now buy at its time
- Price watch: a paused watch no longer swallows its hit
- New-mail routines: a matching mail behind many newer ones is found (up to 50), and the chat says when older mails may have been skipped; if reading that many fails, the newest ones are still read
- A restart or update waits for a mail or payment on its way; one cut off all the same no longer spins for good: the mail asks to check the Sent folder, the pay card says what happened and the Orbi is told
- Connect cards: the Orbi carries on after a sign-in also when the app was closed or reloaded meanwhile; a failed card offers a new link instead of the dead one. A sign-in left over from more than a day ago only marks its card as connected, so the update does not start old tasks again
- Unread: an answer that arrives while the pair page or the settings cover the chat stays unread (dot and title) until you are back
- Browser: the tab title counts new answers also after the tab has been in the background for a while (it asks once a minute)
- Chat: a second window no longer shows a delivered message a second time as "not sent"
- Chat: two windows no longer overwrite each other's unsent texts, and a text sent in one does not come back in the other
- Search and quotes: a jump to an old message loads everything up to it (no more hole in the history), also opens the line it is folded into, and a quote of a message that is gone says so instead of stopping the chat from following new answers
- Chat: older messages you loaded stay after the tab was in the background or the server restarted, and you keep your place
- Mail drafts: a window that was in the background shows the corrected recipient and text, and "Senden" there no longer sends the old version
- Mail drafts: a double click on "Senden" sends once and no longer shows a sent mail as unsent; a failed send keeps its reason on the card
- Chat: an open question card stays when you answer another card; before, it vanished without a trace and could not be answered any more
- Voice input: two quick presses on the microphone start one recording; the second one no longer kept the microphone on
- Chat: "Nochmal versuchen" on an error card runs the failed task again; before, the button did nothing. It says why when that is not possible
- Security: an Orbi with Mac access can no longer reach OrbitBot itself, for example to allow its own cards with a command on the Mac. Such commands, clicks into the OrbitBot window and the app's files are refused without a card, and every server now wants a login, also through the tunnel. The Mac app signs in by itself, or asks once for the login key of the server when it may not read it there, and keeps it in the keychain. A browser on the tunnel asks for it once ([ADR 35](adr/0035-orbitbot-is-the-users.md))
- Security: after ten wrong passwords in a minute the server refuses that sender for the rest of the minute. A password under 16 characters is mentioned in the log at the start
- Security: programs on your Mac can use the Mac access of the OrbitBot app only through the app's own connection to the server, not through its local socket
- An Orbi that works for another Orbi needs your card for more things: a new or changed routine, Orbi or group, because these would later work as if you had asked for it, and your notes in the Brain folder. One card covers reading for the whole handoff, every write has its own
- Orbis see only the open approval cards of their own chat. Until now `botctl app GET /approvals` showed every Orbi the cards of all others, with their commands and texts
- Routines with a webhook: someone who tries wrong keys no longer blocks the right key. Only the wrong ones are refused for a minute
- Pause no longer drops work: a paused routine, an answer of another Orbi or an event goes on with "Fortsetzen". A correction or "Stopp" written during the pause is heard before the old order runs on
- Usage limit: changing the program or model lets the Orbi go on at once; "Stopp" and the stop button cancel the waiting order; a routine stays open until its continuation ends; an answer of another Orbi is no longer lost, also in groups
- Chains of Orbis: an Orbi that asked on keeps its job open until that answer came and passes the result up
- A correction in a new message reaches the running job instead of starting a second one
- Stop also drops answers that had already arrived, so the Orbi stays stopped
- Groups: a late answer that names a member wakes it
- A result of an asked Orbi is no longer lost when it asked on: a silent or failed later turn still brings it, with the files of the first turn
- A correction reaches an Orbi that only waits for another one at once; a question of the user no longer hangs itself on a routine's job
- A message written during a usage limit goes before a waiting routine or answer of another Orbi; several waiting turns can no longer cut each other off for ever
- Two Orbis can no longer get the same name
- New: `POST /api/bots/:id/retry` runs a failed turn again (for "Nochmal versuchen")

- Chat: a tap on a card no longer moves the chat. In the Mac app another unit (°F) or any card that redraws itself pushed the chat up by the height of the card, and it stayed there; "Mehr anzeigen" could throw it to its end. The card keeps its place now and opens downwards, at the end of the chat and further up
- Chat: new messages are followed to the very end again (a line was missing after every answer in the Mac app), also after a tap on a card. Whoever reads further up is no longer pulled down
- Chat: a round button with an arrow above the input bar leads back to the end while that is out of sight. New messages turn it into "↓ 3 neue Nachrichten"; a tap goes to the first of them
- Places card: the map is always there, with a small photo card at every place (photo, name, rating, open or closed). A tap on it opens the page of the place: up to five pictures to swipe through, opening hours of the week, address, phone, website and what the place offers
- One window for the map and the page of a place: the large map stays, the page lies beside it (on a phone: a sheet over it). Another place is a tap away, "Alle Orte" or Escape goes back to the whole map. Nothing opens on top of it any more
- The window grows out of the small map in the chat and goes back into it; the photo of a place flies from its card into the page. Zooming the large map runs at 60 instead of 38 frames a second in WebKit: its picture is drawn once instead of for every frame
- From one place to the next the map and the cards stand still: the page fades over, the old pin becomes a dot with its card again and the new one grows. A chosen pin no longer jumps away from its place, and a card that is pressed or appears no longer moves sideways
- Photos in the chat are shown when all of a photo has arrived. On a slow line the Mac app could keep a photo that was drawn half
- "In Karten öffnen" on the page of a place, instead of "Route anfragen": it opens Apple Maps. The arrow beside it lists the other map apps of the Mac with their own icons (Google Maps, Waze, Organic Maps, Citymapper, HERE WeGo, Magic Earth) and Google Maps, in the browser when the app is missing
- The menu of the other map apps is as wide as the button it belongs to, with the same round corners and larger rows
- A phone number on the page of a place calls: the Mac opens its own calling window and asks first. Both need the new Mac app; an older one opens Apple Maps in the browser
- Flights card: no more sorting tabs. One flight at most is "Empfohlen", one "Günstigster", one "Schnellster", and no flight has two of them. The recommended one is the Orbi's tip, unless another is clearly better in price, time and stops; the other two appear only when that flight really is cheaper or faster than the recommended one
- Flights card: another flight opens while the old one closes, in step with the rows between them; the frame no longer runs over other flights and no text lies over the next row
- Round trip: the card has two pages like a question card, first the way out, then the way back, with dots, "1/2", "Weiter" and "Zurück". A return says what it costs on top ("+36 €"); with another outbound flight than the recommended one the total is marked "ca."
- Round trip: the Orbis look up the return flights as well, with one search that lists both ways; a site that shows nothing or asks for a security check is left for the next one. A card with prices for both ways but without a way back is refused, so the Orbi goes and gets it
- From one hotel or place straight to the next the new photo flies from its small card over the one that is there, like from the whole map. A quick second tap does not cut it off
- Booking sheets (flight, hotel, table): the parts come in one after the other, the mark of the day and the time slides to the new choice, and the hours of another day come in from its side. The line about paying later is gone
- A window that fades out keeps its content until it is gone
- Flights: a total like "ab 418 €" names the cheapest offer, and the price of the picked flight follows from it instead of "Gesamtpreis unbekannt"
- Map: places in the same street stand further apart (the map goes closer), and the round photo of a chosen place no longer covers the card of its neighbour. On a phone two places in one house stand side by side
- Flights card redesigned: every flight is one clear row (times, airports, a line with the stops, airline, price), the chosen one lies on grey with a tick and shows its details; outbound and return are two pages, the total rolls to its new value
- Hotels card like the places: the map is always there, with a photo card (rating, price per night) at every hotel. A tap opens the page of the hotel: pictures, stars, reviews, price and room, what the house offers, check-in, address, phone, its own website and the offer. The server fills in what the Orbi left out, from OpenStreetMap and the hotel's own page
- Hotels with nearly the same name stay apart: chains, other towns and other quarters no longer lend a hotel their photos, address or rating, and what the server adds can no longer make a card be refused
- Booking redesigned: "Buchen" opens a summary (flight tickets, the hotel with its dates) with one field for a wish and the total (or the price of each part, when the total is not sure); its button sends the request at once and shows that it is sent. Before, a half-written sentence waited in a text box. A table is reserved by picking people, day and time
- Products are a row of tiles: a large picture to the edge, the name, the price with the reason, the shop. The whole tile is the button and nothing else is pressed in it; its window has up to six pictures, stars, price, offers of several shops to choose from, pros and cons, "In den Warenkorb" and "Kaufen". The row fades out where it goes on and has one arrow there
- "In den Warenkorb" puts a product into the cart at once, without a message to the Orbi. The photo drops into a bar at the foot of the card that shows the number of items and the total, and the chat moves along so the bar never opens behind the input bar; it opens the cart, where the quantity changes and "Bestellen" sends the order request
- Product photos fill their place: the white a shop leaves around a product goes, and the product stands on a light, almost neutral backdrop, on the card, in its window and in the cart. A photo of a scene fills the box as it is
- Products: the photo flies from its tile into the window and back, and from one product to the next over the one that is there. The other products stand in the foot of the window beside the buttons
- Products without any photo are a short list with name, what it is, price and button, instead of empty picture boxes
- Products: the Orbis read the search pages and then the pages of the products in their own browser (`botctl product`), and the server fills in pictures, price, rating, offers and data from there. A card whose products nobody opened is refused, so a tile without a picture is the exception now
- The logo beside a shop is never the one of the price comparison the page belongs to
- Cart: pictures with the shop's logo as a stand-in, a bin at a quantity of one, the total as the last row and "Bestellen", which sends the order request at once
- Cart: a double click on the bin takes out one item, not the one below it as well
- Cart motion: an item taken out first fades and moves aside, then its gap closes; the last one goes before the sheet closes. The steps stand beside the price, so a row keeps its height when "je …" comes or goes and the + stays under the finger. Putting a product in no longer sends its photo across the card: the button says so, the bar's mark nods and its count and sum roll on
- Product card: "Im Korb" stands on the picture of what is in the cart; "8 Bewertungen", "bei Shop · +24 Angebote" and "Lieferung bis …" say what the numbers mean
- Cart: larger photos, a price per row with "je …" from two on, a larger total and "Bestellen"; on a phone the name keeps the whole width
- Order and parcel: the state stands at the top, the carrier's logo rides along the line to a house, the number and "Bei DHL verfolgen" below
- Pay card: shop, items, address, card and total in one quiet block; a closed card is short: the shop, the sum and how it went, and a new address
- The logo of a shop or airline fades in when it has arrived; until then its letters stand there instead of an empty white tile
- Settings: the icon of a row stands on a tile, as on the cards; "Nutzung" shows each Orbi's share as a bar. In a narrow window an arrow or a figure stays beside its row instead of taking a line of its own
- Settings: a name or an occupation that is typed while the page is drawn anew is no longer lost, and a field chosen while a page still loads keeps the focus. A name the server did not take stays in the field, and a toast says so when the page was left meanwhile
- Places and hotels: photos in the AVIF format are taken as well, and a site that answers only with "www." or only over IPv6 is reached
- Flights: a price for both ways ("249 € (hin + zurück)") and thousands ("7.040 €") are understood, so the total and "Cheapest" are right; "1 Stopp Madrid" shows as a stop via Madrid. For more than one traveller a total appears only when the card proves how its fares read; else it says that the total is unknown
- Hotels: "105 € pro Nacht" reads like "105 €/Nacht", and the price column of the list no longer squeezes; a motto behind a hotel's name no longer keeps the server from finding it (the card keeps the full name), and the page of a portal's search results is no longer taken for the hotel's own
- Work computer window: the state and the hint stand beside the button, the screen has rounder corners, and on a phone the window no longer sticks out to the right
- Calendar card: all appointments of an answer are one card, however many days they cover (before: a card for each day). The week stands on top with a dot for each appointment and a line for holidays, the appointments below; arrows turn to the next week, many weeks become months, and the card opens at the next appointment. A tap on a day shows only that day. Older messages with a card per day are drawn as one card too
- Calendar card: a single day is a leaf of a calendar with the free time beside it, every event a block in its colour
- Mail draft redesigned as a letter: the app's logo and the subject on top, then one sheet with the addresses, the text and the files, "Verwerfen" and one wide "Senden". "Cc hinzufügen" sits in the arrow menu beside "Bcc hinzufügen". A draft that is sent or discarded folds into a short row; a tap on the recipient opens it
- Question cards: every answer is a row of its own, the chosen one gets a ring; an answered card folds into the question and the answer. A question without choices says "Deine Antwort …"
- Approvals, "Du bist dran", sign-in, vault and error cards have one look: a large icon or logo, one title, buttons as wide as the card. The vault card is no longer wider than the others
- Small motion in every card: answers, flights, products, events and cart rows come in one after another, weather bars and the parcel's line draw themselves once, and a card that is answered, allowed, sent or saved shrinks to its short form with a small tick
- Small pictures in the window of a product or hotel have a grey place until they are there, instead of an empty white box. In the cart the second click of a double click on the bin no longer hits "Bestellen", which moves to that place
- Chat: a card comes in together with its text. It was held back by almost half a second and then popped in without its motion
- Chat: in the Mac app a card button reached with Tab stays in view; the chat could jump back to its end in the next moment
- The buttons say what they do: "Kaufen", "Buchen", "Bestellen", "Tisch reservieren" instead of "Kauf anfragen" and "Buchung anfragen"
- Cards that change in place move to their new state instead of jumping (the chosen flight, totals, steps); with reduced motion they change at once
- A new map for places, hotels and map cards: drawn by the server in the app's own light and dark look, sharp on every screen, with street, park and station names that keep clear of the pins. The large map can be dragged and zoomed. Data: OpenFreeMap / OpenStreetMap, no key and still no contact between your browser and a map service
- Places get their pictures and details by themselves: the server takes photos from the place's website (for sights from Wikimedia Commons) and hours, phone and website from OpenStreetMap
- The Orbi's files no longer list the pictures that belong to cards
- Chat: the input bar grows upwards. Files and the reply you answer to stand inside it, and text that reaches the model picker takes the whole width above the buttons
- Chat: the live line, the day ("Heute") and the quiet status lines ("Routine gestartet", "Nachricht von …") are plain text again, without a bubble; notices with a button (error, usage limit) stay cards
- Group chat: the Orbi and its name stand above the bubble again, not inside it
- Pause: the live line ends at once. Since 0.5.0 it went on until "Fortsetzen", because the app was never told that the cut turn had stopped
- Pause: "Fortsetzen" is a small button in the Orbi's colour above the input bar instead of a card in the chat
- A quote is one short line (who, and how the message began), in the bubble and in the input bar; a click on it still jumps to the message

### Fixed

- Batch approval card: opening or closing the details of one item no longer changes the others, and typing an answer keeps the caret when the chat redraws. A vault form in the chat that could not be saved says so.
- A question in between while another Orbi works gets one answer: a short closing line that only says
  the job already runs there is not posted.
- A message written during a pause is answered once: it no longer asks for a short answer first.
- Reading your contacts, messages, mail, calendar, reminders, notes, photos, browser history or passwords on the Mac now asks first, unless your message asked for exactly that. A new reason "Read private data" covers it in Settings → Approvals, also for `botctl mac pull`.
- The fixed words on cards (such as "People" and "Request a table") follow the language you wrote in, not the app's language.
- Several identical "Message from …" lines in a row are now one line.
- A question card refuses one entry that asks several things at once; Orbis also no longer guess a city for a table and say plainly that they cannot transfer money.

## [0.5.0] (version set 2026-12-18)

- Chat: a message while an Orbi works reaches it at once: the running step is cut off, the Orbi answers first and then goes on where it was. Nothing waits for a fitting moment any more. A routine or a job for another Orbi that was interrupted runs on afterwards. The same holds in a group
- Chat: no ready-made messages any more. "Wie läuft's?" gets a real answer of the Orbi; "Dein Computer macht gerade eine große Aufgabe", "Okay, ich hab gestoppt", "Ich hab kurz pausiert" and similar texts are gone
- Chat: only bubbles and cards. Status, routine and handoff lines are small cards, a quote and the name in a group stand inside the bubble, errors and the usage limit are cards, "gehört" and "wartet" under a message are gone, one small chip per day replaces the time lines (the time of a message: its menu → Info)
- Cards: fewer texts. No description lines on questions, sign-in, vault, approval and "Du bist dran" cards; products, places, flights, weather, calendar, cart and orders show only what is needed, the rest is on the detail page or under "Details"
- A paused Orbi shows one card with "Fortsetzen"; a message it was working on when it was paused really goes on then

## [0.4.1] (version set 2026-12-17)

- Chat: the header pill shows only the name of the Orbi or group; the word "Details" beside it is gone (a click still opens the details)
- Chat: a link or card whose site has no favicon on the server is asked for once; before, every update of the chat asked `/api/logos/…?cached=1` again and filled the console with 404 errors. A miss is trusted for 10 minutes, then asked once more
- Chat: the live line no longer says "Öffnet die Datei 600" when an Orbi reads part of a file (`head -n 600 notes.md`); the value of an option of head, tail, nl, bat, less and more is never taken for the file name
- Chat: reading a table also counts with "im", "vom", "on the" and "schau" ("Welche Preise stehen im Sheet?"), and "address" or "machine" no longer count as a verb that fills a table
- Settings → Programme: two programs whose sign-in failed at the same moment both stay marked; before, one could be lost
- Brain folder: `botctl mac run` can no longer copy a whole folder into the brain (`cp -R`, `rsync`, `ditto`) or reach it through a link (also one made earlier or a link to a note), a `..` path, a folder with a dot in its name (`Notes.v2`), or a command that only adds files (`cp -n`, `unzip -d`, `git clone`); those go through `botctl brain write` like single notes
- Fields with a length limit, Safari and the Mac app: the note "Höchstens N Zeichen …" also shows when a typed key, a paste or an emoji does not fit (WebKit cuts it before the page sees it); a key on a full email field shows it in Chrome too. Text from an input method or dictation that is cut only in part still gets no note in WebKit: the page cannot tell it from text that fits exactly
- Archive chats: an Orbi that asked another Orbi counts that handoff line as its newest message, like the sidebar does, so "Chat leeren" no longer archives it again; its preview names only the other Orbi ("Nachricht gesendet an Bea"). A mark the server drops because a newer message came keeps the chat's pin. Malformed marks (`bot:` without an id, a negative time) are refused again, even for a chat that exists
- Chat: a click on a button in the chat (a card's "Gerade nicht", "Fertig", a pay choice) no longer gets lost when the chat updates or moves between pressing and releasing, for example while an Orbi is writing: the update waits until the button is released (at most 3 s), and a release with the pointer where it was pressed counts for the pressed button even if the chat slid under it. Dragging the pointer away still takes the press back
- Chat: a menu open on a mail draft's arrow closes when no chat is left; before, the chat view stopped with an error and the menu stayed on a removed button

## [0.4.0] (version set 2026-12-17)

- Fixed: after a server restart (an update) an open page or the Mac app opens its live stream again and catches up, instead of staying silent until reloaded. This also holds when an SSH tunnel or proxy leaves the old stream half-open: the server now sends a `ping` event every 15 s, and a stream silent for 45 s is replaced
- New: richer chat answers (code blocks with copy on hover, formulas, Mermaid diagrams, links with site icons, wide tables, hover bar with react, reply and more), weather, place, product, mail and question cards, chats can be archived, the Brain folder can be read in the app, programs show how close they are to their limit, text can stand under a card, unread counts at the dot and in the tab title, the coordinator star is filled
- Search: a short word marks the start of a word ("py" marks "Python", not "Hap|py|"), and a routine found through its instruction keeps its Orbi in front ("Mail-Orbi: …"), so equal instructions of two Orbis stay apart
- Settings → Programme: after "Abmelden" a check that started before it no longer brings "Angemeldet" back; a sign-in that ends with a token clears the old state too
- Search: "strasse" still finds "Straße" and "straße" finds "Strasse", but only ß and ss count as the same now: "dass" no longer finds "das", "muss" no longer "Musik", "kasse" no longer "Käse". A word typed half way ("stras") marks the "ß" it reaches, and a typo found through a "ß" in a name is marked too
- Search: a name is found with one letter too few or too many early in a longer word again ("fusball" finds "Fußballtrainer")
- Settings → Programme: "Erneut prüfen" and the "ist angemeldet" note judge the newest check, also when another check replaced theirs; before, it could say "Google hält das Konto noch zurück." although the program worked. A waiting first Orbi still moves to the program you just signed in to
- Settings → Programme: a finished sign-in, a failed or cleared login of a run no longer brings back an old "Anmeldung abgelaufen" or "Angemeldet" from a check that started just before
- Chat: reading a table you have ("Öffne die Tabelle und nenn mir die Preise", "Welche Preise stehen in den Tabellen?", "What are the prices in the sheet?") is a calculation again, not a shopping wish with a product card
- Mail routines: a mail from your own address is skipped (it could start a loop), but no longer in silence: the chat says it once an hour ("Eigene Mail übersprungen", "teste von einer anderen Adresse")
- Mail routines: "Jetzt prüfen" shows what it found in the open card, with the time of the check ("Heute 9:15 · Geprüft: 1 neue Mail, übersprungen: von deiner eigenen Adresse"). An error says what it is: the mailbox is no longer connected, the mail limit is used up, or the mailbox is not answering. A paused routine shows no old result, and screen readers hear the result once
- API: `POST /api/routines/:id/mail-poll` also answers `skipped` (why the mails started nothing: `loop`, `auto`, `filtered`, `dropped_cap`, `dropped_backlog`), and `seen` now counts only the mails this poll read for the first time
- Fields with a length limit no longer cut a pasted or typed text in silence: in every form field a note under it says "Höchstens N Zeichen, der Rest wurde nicht übernommen." and goes once the text is shorter. A field with its own hint or error line ("Was soll passieren?" of a routine, the vault label, setup) keeps that line and its text beside the note
- Routines: in the narrow panel a closed card keeps its two lines when the schedule names a mail address; "Neue Routine" in "Alle Routinen" stays with the main Orbi, even with a group chat open behind it

- Cards: an Orbi can put a text under a card (`botctl show --text-after`, or the card field `afterText` for one card of a list); the chat shows the card, the text, then the next card. A fix with `--replace --text-after ""` removes the old text under the card; a status line names every text it drops; the text under a card keeps the keyboard focus when the chat redraws
- Archive chats: a chat that a new message brought back no longer goes back into the archive when its messages are cleared, and old marks no longer count against the limit of 200. A save the server refuses puts the chat (and its pin) back and shows no "archiviert"; a group's status question no longer counts as its newest message. The "Archiviert" row is no chat row any more
- Archive chats: "Archivieren" in the menu of an Orbi or group chat takes it out of the sidebar (and its pins); the search still finds it. "Archiviert" under the chat list opens the archived chats, a click restores and opens one, and a new message in the chat brings it back by itself. Stored on the server in the setting `archived`
- Brain folder in the app: Einstellungen → Wissen → Brain → "Notizen ansehen" lists the notes of the connected folder, searches their text and shows one note as Markdown (front matter as a YAML block), read only; without a Mac it says so and offers "Erneut versuchen" (`GET /api/brain/notes`, `GET /api/brain/note`, never bridged to Orbis)
- Weather card: the °F/°C switch is 32 px tall on a phone, easy to hit with a finger
- Messages get a hover bar: three quiet icons beside the bubble (right of the Orbi's, left of yours) to react, reply or open the message menu. It shows while the pointer is on the message or the keyboard focus is in it; in a narrow window it sits on the bubble's top corner. On touch the long press stays
- Interim messages: "Version 2.0 failed", "Absturz ohne Fehlermeldung" and "NULL error" count as a problem report again; "keine Fehler", "0 errors" and "fehlerfrei" still do not
- Routines that buy: a saved card that has run out never pays; the user gets the pay card instead, and a new purchase limit for such a card is refused
- Pay card: a card's expiry month is the Berlin month (like the monthly limit), not the UTC one
- Tests: the test cards are valid through 12/99 instead of 12/30, so the checks keep passing after 2030
- Browser tabs in the background: with "Ton" on, a tab keeps its live connection, so a new Orbi answer still chimes there; a tab opened in the background (Cmd-click) also lets its connection go after 30 s
- Unread: the chat you are looking at counts as read after a reconnect too, so the sidebar, the tab title and your other devices no longer show it as unread
- Chat links: the words in the text colour with a fine underline and the site's icon in the same colour (before: the Orbi's colour); in your own coloured bubble the bubble's text colour
- Chat links no longer make the server call the linked site: the icon shows a favicon only when OrbitBot already keeps it for a card, else a globe. A page that slipped an Orbi a link can no longer learn that you read the message, and a long list of sources no longer uses up the logo budget of the shop and travel cards
- *Italic* slants everywhere it is set, quotes stand upright (also outside the chat), and a done task's tick is cut out of its box, so it stays readable on light Orbi colours (gelborange, himmel, limette)
- Code blocks: the copy and wrap buttons in the corner sit on the block's own colour, so they no longer draw over a long first line; wrap on keeps its soft fill
- A table you send yourself stays in your bubble on the right; only an answer that is only a table takes the full width
- Formulas: an amount with the "$" after it ("Abo 10$/Monat, Jahresabo 100$", "5$-10$"), two amounts with words between them ("$10 or 20$ later") and a shell variable ("${HOME}") stay text; "$3$" and "$2 + 3 = 5$" are still formulas. While an answer streams, bold or italic between two such amounts is closed like the finished text
- Formulas and diagrams: an "@Name" in a diagram box or a formula stays text inside the drawing; before, the mention pill broke the drawing (boxes went missing, part of the formula showed as text)
- Diagrams: quoted labels keep brackets (`A["Liste [1]"]`), trapezoid boxes (`[/x\]`) and `A --text--> B` work, and a chart the drawer cannot read to the end stays a code block instead of a drawing with boxes or arrows missing
- Mail draft: the menu beside "Senden" (and the menu of a handoff line to several Orbis) stays open on its arrow while the chat is drawn again, follows it after the chat keeps its scroll spot, and closes when its button is gone (the draft was sent, no chat is left); a second click on the arrow closes it
- Plugins: the access menu of an action ("Erlaubt" / "Zuerst fragen") stays open on its button while the page is drawn again (a sign-in that ends, the detail loaded again); a second click still closes it
- Mail draft: the "Senden" pill presses as one surface, not one half; a disabled half gives no press
- Diagrams: a comment (`%%`), a one-line `accTitle:`/`accDescr:` and a subgraph name with an entity like `#quot;` no longer split at its ";" (before, the chart stayed code or got an extra box), and `A -- ratio: #35;1 --> B` draws again; formulas: a shell path that ends in "_" or "/" before "$" (`${A}_$?`, `${SRC}_old/$@`) stays text
- Streaming: the caret after a list item that ends with a formula, bold text or a link stands at the end of the item and shows again
- Brain folder: `botctl mac run` also refuses a write whose targets cannot be read (a variable, a command substitution, a `{` or `}` in a name) when it names the folder, and `mac push` refuses a note with `[` or `{` in its name there; before, an allowed overwrite card let it change notes without a backup. A glob is judged by what it writes (next entry). Still not seen: writes by scripting languages (`perl -i`, `python`, `ed`, `osascript`), whole folders copied in (`rsync`, `cp -R`), and moving notes inside the folder is refused for now
- Brain folder: a glob in `botctl mac run` is expanded on the Mac, so only what the command writes counts. Copying notes out (`cp ~/Brain/*.md ~/Downloads/Export/`, `cd ~/Brain && cp *.md ~/Downloads/`), a PDF into the folder (`cp ~/Downloads/*.pdf ~/Brain/Anhänge/`) and a folder elsewhere with the same name run again; a note changed through a relative or quoted path (`cd ~ && sed -i '' s/a/b/ Brain/*.md`, `~/"Second Brain"/*.md`) is refused
- Brain folder: a note name with a lone `[` (`~/Brain/'Idee [v2.md'`) is refused again; zsh on the Mac stopped the check at it and the write got through with only the overwrite card. When the Mac does not answer the check (it took longer than 10 seconds, the shell failed), a write that names the folder is refused instead of let through
- Brain folder: copying a folder of thousands of notes out (`cp ~/Brain/*.md ~/Export/`) is checked within the 10 seconds again (the check started three processes per note), and `setopt cshnullglob` or `nullglob` in your `~/.zshenv` no longer ends the check early: the check now says "not in the folder" with its own answer, any other end of the shell counts as no answer
- Brain view: a note over 60 KB shows its start with a short note instead of an error that asked for a heading; a search with more hits than fit says "Die ersten Treffer …" instead of a count that looked complete; a search word with `<` or `&` shows as typed, and a note opened right after typing in the search stays open
- Shopping wishes: Markdown italics (`die *Angebote* bei Lidl`) and "die Tabelle"/"the sheet" as the form of the answer ("Mach mir die Tabelle mit den Angeboten") no longer count as a calculation, so the product card and the shopping hints stay
- `botctl … --help`: a `-h` or `--help` after `--` (`botctl secret run db --env PGPASSWORD -- psql -h host`) and the word of `botctl screen type -h` go to the program or are typed, instead of showing the botctl help
- Card reminders: a price in a calculation ("Rechne aus der CSV menge*preis", "price * quantity", "die Preise aus der CSV") is no shopping wish, but "Summer Sale", "Angebote total reduziert" and "Angebote als Tabelle" still are, and "Vergleich die Preise von iPhone und Pixel" loads the shopping module again. The file you asked for answers every card wish (appointments, a comparison, the weather as a file); only a named product ("Schuhe unter 80 € als PDF") still gets its card. When no card fits, the Orbi ends quietly instead of posting "Hier passt keine Karte …"
- `botctl say`: "-ok" or "-Ende-" are text again; only a switch the way botctl writes one (`--help`, `-h`) is refused, also with files
- Weather cards: the °F/°C switch changes every weather card of the chat at once (before: only the tapped one, the others jumped later); its buttons are 24 px high; a real card holds a week (7 days), so "Mehr anzeigen" shows up
- Place cards: an open map keeps its gap to the list, and places without pictures keep the card's text edge
- Product tiles: a name cut off on its one line shows in full as a tooltip
- Chat focus: every block of the chat (messages, cards, the paused row, the load error, the first suggestions) keeps the keyboard focus across redraws, a tap never opens the screen keyboard, and a card whose request fails gives the focus back, but not once you type in the message box meanwhile (a later Enter no longer sends the answer again)
- Cards: a shop, parcel or link card shows a logo only when OrbitBot already keeps it, so a site an Orbi wrote into a card no longer learns that you read it; listed airlines and carriers and the shop of a pay card still load theirs
- Diagrams: a ";" inside a label or an entity like `#quot;` no longer splits the statement, `A --oB` is a circle edge again and an `accDescr { … }` block is skipped; formulas in Chinese or Japanese text (`公式$a^2$。`) and `${x}^2$` render
- Code blocks: the copy and wrap buttons in the corner show their hover and press fill again

## [0.3.9] (version set 2026-12-16)

- The six bugs the Opus bug hunt found but left open:
  - Pay card: an expired card is refused before the purchase approval is used up ("Die Karte ist abgelaufen."), also a saved card
  - Purchase limits: a limit card that cannot be saved ends only the new request, never a limit you already allowed
  - Groups: an Orbi's final answer is never rewritten after you wrote; its new text comes as a new bubble (and counts as unread)
  - Interim messages: "keine Fehler", "fehlerfrei", "0 errors" and the like are no longer taken for a problem report
  - Secrets: two secrets that overlap are masked as one stretch, nothing of either stays readable
  - Chat search finds "Über" when you type "über" (case is ignored for every letter, not only a–z)
- An Orbi that called `botctl say --help` no longer posts "--help" into the chat: `--help` after any command shows the help, and the server refuses a message that is only a switch
- No extra "Hier passt keine Karte …" bubble after the file you asked for ("Ergebnis als Datei"), even when the message names a price column
- The chat list preview shows a linked file or page by its name, never "Name(datei:/Users/…)" with the full Mac path
- A new group with an instruction introduces itself from that instruction instead of asking what the group is for
- Search: a message hit is plain text that starts near the match, with the search word marked (no Markdown stars, a file link only by its name, never its path on the Mac); an Orbi or routine found through its job or instruction shows that text with the word marked; a typo is forgiven only in names, so "hilfe" no longer finds every Orbi whose job says "Hilft"; quotes, the thread line and the screen reader read a message as plain text too
- Programme: the page shows the last checked sign-in state at once and replaces it when the live check is done, instead of several seconds of "Programme werden geprüft …" (`GET /api/harnesses/auth?known=1`)
- Nutzung: the amounts are called estimates ("Geschätzte Kosten"); with a subscription they are only a guide, the subscription is what you pay
- The sidebar has no Skills button any more (maintainer's request): Skills stays a settings page and is found by the search
- Orbi answers have a new look: code blocks have no header any more, sit on a darker surface with a fine rim and soft colours, and show the copy button in the top right corner only while the pointer is over them (or the keyboard is in them); a click copies and shows a tick. A one-line command is the same block.
- Text in answers: headings a step larger, *italic* now really slants, chat links carry the site's icon (GitHub mark, a known brand's mark, else the site's own favicon via the server, else a globe), quotes keep the text colour beside their grey bar, nested lists have hollow circles, numbers are grey, done tasks fill their box in the Orbi's colour, and a message that is only a table is one box as wide as a bubble.
- Formulas and flowcharts in chat answers: `$a^2+b^2=c^2$` in a sentence and `$$…$$` on its own line are drawn as real formulas (powers, indices, fractions, roots, Greek letters, `\text{}`, sums), without a math library (a small TeX subset turned into MathML); prices like "5 $" or "$5 und $10" stay text. A finished ```mermaid block with `flowchart`/`graph` LR, RL, TD or BT is drawn as rounded boxes with fine curved arrows (edge labels, dotted and thick lines, `&`); other Mermaid kinds and a block that is still streaming stay a code block. The Orbis are told to use both (`share/prompts/CORE.md`)
- Weather, place and product cards have a new look: the weather card has a °F/°C switch, wind and humidity on their own line, five days with "Mehr anzeigen" for the rest, rain chances in blue and a foot with the source and the time; place cards show the category and address on their own lines, a larger picture with the rating on it and the source in the foot (new optional `source` field); product tiles show the picture on white, the name on one line, "price · note" on two and the shop at the foot
- Chat cards: the e-mail draft has a plain envelope header, a quiet "Verwerfen" and one light "Senden" pill whose arrow opens "Datei anhängen" and "Bcc hinzufügen" (an empty Bcc row stays hidden until then; sending still needs the click on "Senden"); an Orbi's pictures and files come under its text; a question with one answer shows round, filled A/B/C plaques
- Brain notes change only through `botctl brain`: `botctl mac run` and `mac push` refuse to write a note into the connected Brain folder (`409 brain_use_botctl`; other files like a PDF still go there), so a replaced note always keeps its backup; every turn tells the Orbi so, and the work step reads "Sucht/Liest in deinen Notizen" or "Schreibt in deine Notizen" instead of "Arbeitet an deiner Anfrage"
- Unread is a number: from two new messages a chat's dot in the sidebar shows how many (99+ at most), and the browser tab title shows the total of all chats, "(3) OrbitBot …", also for the open chat while the tab is in the background (`unread` of an Orbi is now a count, like a group's)

## [0.3.8] (version set 2026-12-16)

Both sessions of 2026-12-16 together: the Opus bug hunt (released alone as 0.3.7) and the Orbi messaging and settings work. That work was live for a short time on 2026-12-16 as 0.4.0; at the maintainer's request both are numbered 0.3.8 instead, with the same content.

- Orbis name no sources or source links unless you ask for them, also after research and web searches (answers to other Orbis may still carry their evidence)
- Messages between Orbis: the asking Orbi says in a sentence what it wrote and, when the answer comes, what came back; the asked Orbi says in its own chat what it was asked (`botctl say --here`, once per job, never counts as an approval)
- A click on "Nachricht gesendet …" or "Nachricht von …" opens the conversation of the two Orbis (`#pair=a,b`, `GET /api/pairs/:a/:b`): every message they ever wrote to each other, like a chat, with "Chat schließen"; files the asked Orbi showed are file cards there, and a line to several Orbis offers one conversation per Orbi
- Links in chat answers are the site's name in the Orbi's colour with a fine underline ("Amazon", not a card or the full address); readable in every Orbi colour and in groups
- Settings: "Proaktiv" instead of "Eigenständig melden"; Brain is one short row; Skills is its own page (sidebar button and menu entry, no back link); Nutzung shows costs only, simpler; the font choice no longer jumps and has enough contrast; a dialog keeps its top edge when its content changes (and stays centred while it loads)
- Memory summary: one combined summary for all Orbis, made in the background (you can leave the page), kept and opened with "Letzte ansehen" in a large window; a restart during a run says it was interrupted, deleting an Orbi removes the old summary
- Programs: "Verwalten" shows the account e-mail, plan, sign-in and models, without "Genutzt von"; Composio has one "Abmelden" button; "MCP-Server hinzufügen" is short and technical; a Google account that Google holds back for Antigravity now says "Google-Konto bestätigen" with a button to Google's verification page instead of looking signed out
- A restart removes the throwaway containers the last run left, only its own (each server marks them with its data folder)
- Fixes after the review: a link's name is the site the browser really opens (a disguised address never shows as "Amazon", look-alike letters from other scripts show the real address); Codex shows its account e-mail also with a long sign-in token; the throwaway containers of the last run are removed before the server starts new ones; on the pair page Escape first closes an open settings window, and a broken `#pair=` link opens the chat; links on the pair page take the sender's colour, as in its chat; at the bottom of the window a dialog scrolls a little instead of moving its title (the address form in Tresor); Nutzung counts tasks without a reported cost instead of saying Claude Code reports no costs, in one sentence with the programs that report none; a link whose words are an address ("learn.chatgpt.com") shows only the site's name
- Privacy: through `botctl app` an Orbi reads only its own messages with other Orbis (`GET /pairs/…` only for one of the two, with a card in a relayed turn; `GET /delegations` only its own; the missions of `GET /missions` only of its own chat and its groups) and no longer sees the e-mail, organisation, plan or masked key of your program accounts (`GET /harnesses/auth`)
- Pair page: the files of an older job no longer go missing after many newer messages, and a job that is still working, waits for an approval or failed keeps its status line under the files it showed
- Opus bug hunt (20 agents in parallel, one per area, each bug proven by a failing test first; 59 fixes in all). Highlights:
  - Chat: a restart never posts a group member's held text in the direct chat; a show that overflows a bubble says its sentence once
  - Aufträge: a stopped plan drops its mirrored task note, so the next turn does not get the stopped goal back
  - Harness adapters: Claude errors that sit only in `errors` are reported (lost-session recovery and limit detection work again); Codex "Reconnecting…" lines are no failure and a failure counts once
  - Secrets: the longest secret is masked first across vault and 1Password values
  - App bridge: an encoded `?` no longer hides whose file or routine a path names; another Orbi's purchase grants stay hidden
  - Mac and sandbox: earlier card answers no longer use up the Mac wake-ups of a new one; an SSH stop with an empty pid file still closes the browser; the live screen ends when the screen no longer takes input
  - Files: attachments are never read beyond the upload limit; a media type needs a subtype; expired brand logos leave the disk
  - Runs: a run's timer and API token end on a panic too; a time in the DST gap gets its own error
  - CLI and settings: `botctl` encodes the request target and rejects flags without value; overflowing minute settings and infinite `SANDBOX_CPUS` are refused
  - Web: Tab out of a popover returns focus to its trigger; routine planner reads "um 12 am Freitag" and "am Abend" right; links with a broken `%` escape no longer stop the app; more mail, cart, watch and payment lines in English; @mentions of names with `&` or `'` become pills; the command palette reopened during its fade-out stays open; the cart prints a clean whole quantity
  - Plus fixes in shop, mail, approvals, auth, groups, mail triggers, travel/teach/plugins, the macOS app and the deploy scripts

## [0.3.7] (version set 2026-12-16)

- The Opus bug hunt alone; all its fixes are listed under 0.3.8

## [0.3.6] (version set 2026-12-16)

- `botctl app PATCH /bots/<id>` of another Orbi needs no card either, the same as `botctl orbi update`: approval cards stay for money, sending, deleting for good and publishing

## [0.3.5] (version set 2026-12-16)

- An Orbi changes its own name, role, model, speed or look without an approval card (maintainer's decision); changing another Orbi still shows the card

## [0.3.4] (version set 2026-12-16)

- One answer, one bubble, also when the Orbi says its whole answer as an interim and then ends its turn with the same text: the closing text takes the interim's place (found on production 0.3.3 with Coder)

## [0.3.3] (version set 2026-12-16)

- English: 22 more server and card lines have English twins; name patterns take one name only, so longer stop lines are no longer half translated
- Tests: the sign-in, timing and WebKit highlight tests wait for what they check and no longer flake under load
- Prompts reviewed: fewer questions and no approval talk outside money, sending, permanent deletion and publishing; purchases, bookings and deposits all go through the pay card (the server refuses a money approval); after a draft the Orbi offers to send instead of asking for the address; no tool names, IDs or English rules left for the Orbi to copy; duplicate rules merged.
- Keyboard and screen reader audit (`keyboard-cards.spec.js`, light and dark): the mail draft's subject, text and the card form fields now show a focus line when reached with Tab, and the chat is no longer one big live region (it was rebuilt on every change, so a screen reader could read the history again); a small status line now says each new Orbi message once. Tab order, names, contrast, Escape and reduced motion of the cards, sidebar and settings were checked and are guarded by the spec
- Handoffs read calmly: the asker's sentence shows the asked Orbi as the inline orb and coloured name even without "@" (lighter weight); only one announcement bubble per handoff; answers that come in back to back merge into one quiet line; a failed, timed-out or stopped handoff says "Keine Antwort von ‹Orbi›" / "Angehalten: ‹Orbi›" in the same grey instead of red; and every "Nachricht von" line now sits before the asker's summary (the server writes it when the answer reaches the asker, also mid-turn). Prompts: one `--say` for a fan-out, chains told naturally.
- Fixes: the weather card for another day ("morgen") no longer shows today's hours or "Heute"; standard answers stay short (about 80 words, longer content as a file or card) and no longer get headings by length; three flaky timing tests are steadier.
- A new Orbi greets in one sentence ("Wobei soll ich dir helfen?") and no longer shows an onboarding question card right after it; only if the first reply leaves its job unclear it may show at most one short question card.
- Prompts: a mail draft is written and shown at once without asking for the address first (recipient left open until sending), and a shop that could not be reached is said plainly ("nicht erreichbar").
- A new Orbi is no longer woken a second time to ask its first questions: the server's forced "stell jetzt deine 2–3 ersten Fragen" turn is gone
- One answer, one bubble: when the Orbi sends its whole answer as an interim `say` and again with `--final`, the final takes the interim's place instead of adding a second near-identical bubble (short status lines stay); the prompt says the result goes out once, only with `--final`.
- Gate review fixes: in a group a new question to an Orbi that already answered the same asker ("@D und das Wetter morgen?") wakes it again, while a line that only refers to its answer ("laut @D …") still does not; an answer counts only if the Orbi's turn had read the question or it names the asker; a final replaces only the newest interim, compares content words (not filler) and never replaces an interim with a problem, warning or money; the announcement bubble before a handoff line stays the only one after it became the final; new Orbi lines in groups and a promoted answer are now announced to screen readers.
- Layout stress test (`stress-layout.spec.js`): link chips are readable on your own coloured bubble, wide tables and the 8-column card scroll sideways instead of breaking words, the weather card keeps "Morgen" and long city names whole, a phone shows the Orbi's name in the header and one-line composer hint, and the window bar buttons have a 32 px tap area.
- Groups: a mention wakes an Orbi once. An Orbi that already answered another Orbi's `@` is not woken again by it or by a later message of the same Orbi that only quotes the answer, and an asker whose question was answered sums up once instead of twice. An empty Orbi text is never saved or shown.

## [0.3.2] (version set 2026-12-16)

- Status and safety nits: while an Orbi waits for you (question, form, handoff, approval) "Wie läuft's?" says so; "heute Morgen" is not tomorrow; passwords or tokens inside a saved website address stay masked; a late "Erlauben" on a login card is kept for 30 minutes.
- Second live test fixes: saved logins no longer blank their own website, user name, e-mail or labels in messages and in what the Orbi reads (only passwords, codes, keys, tokens and card numbers are masked); a foreign-site login card exists once per request (a retry reuses a waiting card, dead ones are closed) and reads "Dein Login für localhost auf 127.0.0.1 eintragen?" with the full address in the details; the weather card leads with the asked day even when the Orbi forgot `--day`; "Wie läuft's?" after the result is shown says "Ich bin gerade fertig. Brauchst du noch was?" and never names a tool step.
- Chat cards and bubbles, one look: question options carry A/B/C letter badges and an answered card keeps its pick in the Orbi's colour while the rest fades; block cards sit 12 px under their bubble like every other card and use the same title weight; file chips use the card hairline and fill; tables in bubbles are one soft box with thin row lines, quotes are quiet.
- Orbi prompts: fewer question cards (it decides sensible defaults and says what it chose; it asks only when a wrong guess costs money, sends something, deletes for good or wastes a lot of time), no "can't" before checking and no text that a shown card contradicts, short chat bubbles (longer content as file or card), always the person's language and never third person, and no screen takeover right after a filled login card.
- Real-chat fixes: the Orbi no longer repeats "Mac nicht verbunden" from the history (the per-turn Mac line
  says the state is only the start of the turn and the check is `botctl mac run`, which waits for a reconnect);
  "Okay, ich hab gestoppt." is no longer posted (nor shown as an error) when nobody pressed stop (a cancelled
  handoff, a retry of a turn that was already done); the status answer sounds human ("Ich bin seit 5 Min.
  dran: 1 von 2 Schritten erledigt. Ich arbeite gerade an: …"); done check-in wakes of earlier days are deleted;
  the slow-Mac notice says what happens and that nothing is asked of you.
- Live-test fixes: "Wie wird morgen das Wetter?" leads with and highlights tomorrow (`botctl weather --day N`, card
  field `focus`); the weather never asks for a place (known place, else Berlin, said in one sentence); a file
  sent with `say --file` is the result, so no second summary bubble follows, and no "not tested" note;
  the "Nachricht von ‹Orbi›" line also shows when the asking Orbi read the answer itself; onboarding questions
  the person never answered leave no grey "Im Chat beantwortet" card; a login card names the site's host
  ("localhost", not "localhost4271"); a saved user name is no longer masked as •••••• (passwords and codes still are).
- Friendlier fixed texts: stop, restart, time-limit, sign-in, quota and connection messages (chat, errors, toasts) are short Du-form German without words like server, harness or quota; the English twins follow.
- Approvals: an Orbi asks only for spending money, sending in your name, deleting for good and publishing
  publicly. Logins, calendar reads, system and lasting changes need no card any more (an "Erst fragen" rule
  still forces one; a login on a site the entry does not list and the Mac screen keep asking). Private
  deploys, drafts and previews are no publication, and cards no longer show server or tool names.
- Logins work without a screen takeover: the card asks only for e-mail and password and shows the website
  (`site`) it binds, `botctl browser login` fills, submits and handles two-step pages and codes, and the
  Orbi goes on by itself after the card is filled.
- No harness text becomes a chat bubble: a run that showed a bubble or a card never posts its closing
  text, and "No response requested." is dropped.
- Pause lines are friendlier ("Ich warte, bis du fertig bist."); a second final answer replaces the first
  quietly (no "Korrigiert" line, no mark); long answers need no headings.
- Handoffs between Orbis have a new look: the asking Orbi writes one sentence as a normal bubble (its
  `@Name` is the Orbi's small figure and name), then one quiet centred line "Nachricht gesendet ‹Orbi› Name".
  The answer is its own line "Nachricht von ‹Orbi› Name" at its own time. Several sends in a row merge
  ("Bea und Nova", "N Orbis"). No box, chevron, state words or times; the line still opens the brief and answer.
- The "korrigiert" mark under Orbi bubbles is gone, and a correction passed to another Orbi shows only in the opened line.
- The login card is a compact row (key tile, "Bei … anmelden", "Tresor · Öffnet ein sicheres Formular", "Öffnen").
  "Öffnen" shows a small dialog with only the listed fields, an eye to show the password and a note that the Orbi never
  sees it; afterwards the row says "✓ Gespeichert". Address and card forms use the same row and dialog.
- The "Du bist dran" card uses plain copy, and the user bubble after a click shows exactly the button's words ("Erledigt").
- File and link chips are soft chips in the app font: file icon and bold file name (the folder is in the tooltip),
  globe icon and link text or domain. `[text](https://…)` and bare links look the same.
- All cards share one primary button colour, gap and hairline (`--karte-primaer`, `--karte-gap`); card titles use
  one colour and type; `blocks.css` uses the type tokens. Headings in bubbles are body size and semibold, lists and
  paragraphs sit closer.
- The order card shows its status in the app's language: the server also sends the order's
  state name (`state`). Cards stored before keep their German text.
- The routine planner reads spoken times: "halb 8" is 7:30, "viertel nach/vor", "dreiviertel",
  "half past" and "quarter past/to" work too, and "abends" or "in the evening" moves the hour to
  the afternoon.
- "Später fortsetzen" in the first setup now says (tooltip and screen reader) that setup continues at the next start.
- Settings use the 0.3.0 order again (OrbitBot · Verbindungen und Nutzung · System und Zugriff) with fixed
  groups that no longer fold away. The sidebar shows "Plugins" again; routines live in the right panel only.
- Settings → Wissen opens each Orbi's memory in a window over the settings and has a "Zusammenfassen" button
  for one short summary of what all Orbis know.
- Mac app: "Mac-Freigaben" now detects Full Disk Access (`permission_status` answers `fullDisk`;
  the drag helper guides it too), shows "Wird geprüft …" instead of an old "not allowed" until the
  first fresh read, and the first notification answer no longer starts as unknown. Signing scripts
  check that the signature names the certificate and warn when permissions would reset.
- `POST /api/memory/summary` writes one short summary of every Orbi's memory and `USER.md` on demand (Sonnet, else Sol; nothing stored).
- Settings pills (Sprache, Hell/Dunkel/System, Länge der Antworten, Woche/Monat) glide on the
  click instead of a server round trip later, and carry the glide on through the page rebuild without
  a jump back. Woche/Monat keeps the shown numbers until the new ones load instead of blanking the page.
  A new language lets the pill finish its slide before the page reloads (at once with reduced motion),
  and arrow keys move the pills.
- The language setting is the app language. Orbis reply, also in cards, in the language of
  the user's latest message and use the app language only when that is unclear (no words,
  only a file, a card answer, a routine or a background turn). Settings → General → Language says so.
- The Tresor page is rebuilt: one "Neuer Eintrag" button with a kind choice, rows that show a
  delivery address in full and a card as scheme, last four digits and expiry (secrets stay
  masked), an edit form that fills in an address and keeps the kind, checks at each field
  (card number, expiry, security code, required address fields) and no double saves. Notes keep
  their lines, countries are saved as codes. `PATCH /api/secrets/:id` removes a field set to
  `null`, and `form-values` of a card adds `brand`.

## [0.3.1] (version set 2026-12-15)

- Direct and group chats accept files without a caption. Retrying an ordinary send with
  the same `clientId` in that chat returns the saved message, even after a restart.
  A new message to an empty group returns `409 group_empty`.
- Clearing a chat returns `409` while work is queued or a mission is open. A successful clear
  resets the AI sessions for that chat. Group and delegated turns share the global run limit.
- After a restart, the server restores pending Mac waits, provider deadlines and the
  finish reminder count for open missions.
- Routine times appear in device time. Recurring schedules support `CRON_TZ`, skip missing
  minutes and run a fixed time only once when the clock repeats an hour. A group routine stays open
  until the discussion finishes. A one-time routine waits while its group is busy and is
  skipped only after downtime.
- Restart and stop fixes: after a restart a finished group routine is closed even when the
  user wrote since, and a stopped routine stays stopped. Stopping a group during its
  introductions stops all of them. A stale Mac wait never removes a newer one of the same Orbi.
- A group message is saved together with its first-round turns, so a restart right after
  sending still gets it answered and a retry with the same `clientId` adds no turns.
- A turn that a restart interrupted runs again at most once. If it is cut off a second time,
  the server reports it and fails its routine run or delegation. In a resumed turn, earlier
  cards and the user's words no longer allow an action without a card. Only standing rules
  still allow it, and money always asks.
- A picked card option is saved in the same write as its answer, so a retry with the same
  `clientId` succeeds instead of returning "already answered". A retry also queues a saved
  message whose request failed before its turn started. Reusing a `clientId` with different
  text, files, reply or answer returns `409 client_id_reused`.
- A file deleted after it was sent no longer fails a resumed or continued turn on an SSH
  computer. The Orbi is told it is gone.
- An Orbi that asks a free Orbi lends its run slot straight to that Orbi's turn, ahead of turns
  already waiting. When its wait ends it gets a slot back before anyone in line; if none frees
  up within 10 seconds it goes on above the limit until the next turn ends.
- Typing "Stopp" no longer holds up other chats while the computer run is ended over SSH or
  docker. The Orbi starts no new turn while the stop is in progress (at most 30 seconds, see
  below), and a message sent right after the stop is kept.
- Interval schedules such as `*/15 * * * *` keep running through the repeated hour when the
  clock goes back. A fixed time such as `30 2 * * *` still runs once.
- Stop and restart fixes: a stop of a running turn or of a delegation is saved before the
  worker exits, so a restart in between no longer resumes the stopped work. A finished or
  stopped turn never starts again from a stale copy, and a retry never queues a turn that is
  still between its end and its final status. A group routine discussion cut off twice by
  restarts ends its run as an error.
- Purchase grants: a turn resumed after a restart never pays on a grant, an Orbi's rename of its
  routine ends the grant, and `?testTrigger=schedule` is ignored for an Orbi's `botctl app` call.
- A group routine run counts only errors from its own turns. An error in a member's direct
  chat or in a later discussion no longer marks it failed.
- Stopping a group also marks an older routine discussion that is still running as stopped,
  so a restart does not report that run as done or failed.
- A run slot is no longer lost when an Orbi's turn ends (stop, pause, time limit) while it still
  waits for an approval, a handoff or `botctl ask`. Before, two such stops with the default limit
  of two stalled every Orbi until a restart.
- No slot is lent to an asked Orbi that waits for its usage limit or is still being stopped; the
  asker keeps it.
- A stop holds the Orbi's queue for at most 30 seconds while it ends the computer run; SSH calls
  give up after 15 seconds without a connection or 45 seconds without an answer. The hold is
  also freed if ending the run fails. A shutdown also ends computer runs whose stop is still in
  progress, and resetting the computer waits until the stop is done.
- Mac app: setting up on this Mac starts with "Dein Mac wird vorbereitet" (Preparing your Mac).
  The automatic update of the local VM moves the progress bar with the real upload and install
  steps. Cancel stops an update until the installer starts, and cancelling while the VM starts
  ends the wait at once.
- A refused or expired purchase grant now says the routine keeps ordering with a pay card per
  purchase (it said "Freigabekarte").
- Docs: `npm run check:docker` runs the five pay container tests against a real docker. The docs
  now cover the Mac app's private VM and existing installations, what a restart does to a pause,
  and mark superseded parts of older ADRs.
- Desktop app (web UI):
  - Sending: every message, card answer and card request goes through one outbox with a
    `clientId`. A send whose answer got lost can be retried without a duplicate, also after a
    reload. Changed text, files or reply target get a new key; `409 client_id_reused` shows
    "Nicht gesendet" and the retry uses a new key. A request from a card goes only to the chat
    of that card, its dialog closes once the server has it, and a double click on
    "Kauf anfragen" sends one request.
  - Routines: a new routine starts with the Orbi asking what and when, then an editable summary
    before saving; "Mit <Orbi> im Chat klären" hands everything typed to the chat. Changing a
    routine saves only what changed, mail and price routines included. "Alle Routinen" lists
    every Orbi's routines with status and next run; purchase limits show at the routine, in the
    overview and under Freigaben.
  - Settings: a profile page (name, job, picture, reply length, shared instructions) and a
    restructured navigation. A page whose data fails to load shows the error where it belongs.
  - Files panel: thumbnails (pictures, video frames, waveforms, tables, text) from one shared
    cache, sorting and grid or list view. PDFs show their type icon in the browser.
  - Setup, search and chat: clearer sign-in with copy status, Escape in a text field leaves the
    field first; routines can be opened and created from search; a cleared chat drops its unread
    mark; scrolling to an item keeps it clear of the header.

## [0.3.0] (version set 2026-12-15)

- Mac app start and setup (2026-12-15, maintainer's order): opening the app shows the old Orbit loader (one Orbi flowing from form to form and colour to colour, widening into light when connected) with a progress bar; it speaks only when something takes long, and "Abbrechen" appears after 10 s. The choice page marks "Neuer Server" as recommended and sets "Auf diesem Mac" apart below a line; that way first explains what it needs (a few GB download, 30 GB free, works only while the Mac is on) before anything is downloaded, and its install steps name the Mac instead of a server. "Wo finde ich die Daten?" shows one provider at a time (chips) with the menu path to the IP address and the root password. "Keine Verbindung" is a proper page with "Erneut versuchen" and "Anderen Weg wählen"; it no longer offers to start a local server. The Composio key steps have a title each and the menu path. The loader draws with a copy of `orbicore.js` (`apps/macos/ui/orbicore.js`; a test keeps it equal to the server's).

## [0.2.0] (version set 2026-12-15)

- The Mac app can connect to an installation, set up a new server or run a private Ubuntu
  VM on Apple silicon. It verifies server bundles, updates the local VM automatically and
  offers remote updates. The menu lets the user pause Mac access and read its activity log.
- The [chat revision](adr/0023-chat-as-messages.md) shows progress and results as messages
  and delegations as expandable lines. Each group member can speak and post up to two ordinary
  interim messages per request. One member can summarize the discussion.
- The [pay card](adr/0031-pay-card-in-chat.md) approves one order and amount. “Karte merken”
  defaults to on and saves the card with its CVC in the encrypted vault. Later purchases offer
  the last-used card first. Choosing a new address cancels the order and restarts checkout.
  Users can cancel from the pay card. Products and hotels scroll horizontally, with “Alle N zeigen”
  at the end. Answered handoffs show the Orbi's message and the user's answer in chat.
- Approval and question cards (2026-12-10, maintainer's order): approval cards no longer expire, background cards included; only money cards (`order:`/`grant:`, D20) still run out after 15 minutes, and no card shows a clock any more. The pay card shows every digit while typing (the security code is a text field, so the browser no longer offers to save it as a password) and "Karte merken" is a switch that survives a re-render; the card number groups itself in fours and the expiry gets its "/" by itself. An approval's title now says in plain words what happens, with "<Orbi> · <kind of step>" under it; why, the whole text and the command are folded into "Details"; "Erlauben" of a deletion is red. Question cards mark the recommended option with a pill in the Orbi colour, pick with a cleaner animation (fill grows, dot follows) and are a little tighter; a yes/no question sits in one row. Provider logos (model picker, plugins) lost a white background that a step 8 shop-logo rule gave them. New gallery `tests/web/gallery/alle.html`: every chat card in every state, with a comment box under each.
- No automatic attachments any more (2026-12-08, D26 of the chat plan): a message that names a file by path or chip no longer gets the file attached (a plan revised five times in a group came five times). Files reach the chat only with `botctl say --file`, and a file whose content is already in the same chat (direct chat or group, user uploads and the files inside an uploaded folder included) since the user's latest message and within 15 minutes is left out, so "schick sie nochmal" still works; the Orbi is told. The prompts say: send a file only when the user asks for one or the result is a file, each at most once; prompts and commands in a code block; `@Name` for another Orbi; keep a sourced result when the user contradicts it without a source; the recommendation of a question card in the `recommended` field, no exclusive option in a multi-select card; at most one interim.
- Chat fixes from real chats (2026-12-08): only `@Name` shows an Orbi pill (an Orbi named "Brain" no longer pills "dein Brain"); bare `/orbitbot/…` paths are the same copy chip as every other path; question cards mark the recommended option and "(Empfehlung)" in a label becomes `recommended`; the server holds the third interim (was the fourth); the slow-Mac notice comes only while a request is still quiet, without the graphics sentence, and does not use up the Orbi's interims; "Wie läufts?" no longer shows the user's own first line as the current step; work steps hide temporary and screenshot file names and merge repeats; near-identical bubbles are held (not when a negation, number or name differs); the approvals classifier no longer takes ffmpeg/magick option lines after a broken line continuation for a hidden `rm`, judges zsh's `-` precommand and `noglob`/`nocorrect`, and treats `#` as a comment only after a blank.
- Steadier tests (2026-12-08): unit tests no longer fail at random (two files wrote the English setting into the localStorage all test files share; 4 of 13 full runs failed before, 10 of 10 pass now); the server test helpers wait 30 s everywhere and cannot hang on a stuck socket; the 26 MB upload check is its own test that retries an empty reset answer; end-to-end checks wait for the animation or the settings page to be done instead of fixed pauses. New tests: `Db::search`, group silence and mentions, skills, error codes (the web test now reads them from `error.rs`) and the model picker. No server bug found.
- Preview and "Öffnen mit" (2026-12-08, maintainer's order, [ADR 25](adr/0025-open-files-on-the-mac.md)): every document card opens one preview window (`core/file-preview.js`) for pictures, PDF, video, audio, text and code with colours, Markdown, CSV and TSV as a table, JSON and HTML as source; the arrow keys leaf through the files of a message. Office and iWork files get a card with a download in the browser. In the Mac app the window has "Öffnen mit ▾" (the default app first, then the other apps macOS lists, then "Im Finder zeigen") and a macOS thumbnail for office files. The app takes only an attachment id and an app from the list it handed out.
- Less space on the Orbis' computer (2026-12-03, maintainer's order): temporary files go to the disk (`TMPDIR=/orbitbot/tmp`) instead of the 256 MB `/tmp` in memory and are tidied after two days; the daily program refresh also removes build cache unused for 48 hours; Orbis keep small things and put finished files over 10 MB on the Mac, and `botctl mac push` refuses (`mac_full`) when less than 5 GB would stay free there.
- Rest points of the stress test (2026-12-03, maintainer's order): a program name written out at the start of a command (`B=/usr/local/bin/botctl; $B …`) is read on every computer; a forced push to a repository inside the Orbi's own container asks no more; copies of passed-on files go after a week; after a restart an interrupted order goes on by itself, once, as background work; words answered mid-turn start no second answer; a member of a group hears who answered already; delegation sessions are kept per task.
- The Mac stays usable while an Orbi renders (2026-12-03, maintainer's order): commands give way on the CPU, and once the GPU is busy they run and pause in turns. The user is told once per turn when a command takes longer than 20 s.
- What the user writes while an Orbi works reaches it before its next tool call. Before, `botctl say` was refused and the text could get lost (found live, 2026-12-03).
- Brain (2026-12-08, [ADR 28](adr/0028-brain-folder.md)): the user can connect a notes folder on the Mac under Einstellungen → Personalisierung; Orbis search, read and write there with `botctl brain`. Without a folder, `botctl brain search|read` use the Orbi's memory and `USER.md`, and writing is refused.
- Groups keep to their topic and members not in charge stay silent; at least one answers ([ADR 20](adr/0020-group-conversations.md), 2026-12-03, maintainer's order).
- Chats stay apart (2026-12-03, maintainer's order): in a group an Orbi no longer gets the task note, the work log of its memory or, through `botctl history`, the direct chat. `--chat direct|<group>` looks into another of its chats on purpose, both ways. Claude Code's own memory is off.
- Deleting (2026-12-03, maintainer's "eigene sachen … darf er löschen" and "in der fragekarte soll stehen auf einfacher sprache wieso er löschen will", [ADR 16](adr/0016-one-approval-per-request.md)): an Orbi in its own container deletes its own files without a card; a command that only reads is no longer taken for a deletion (a program name in a variable, flags on the next line). Every other deletion needs a reason in plain words (`--why`, `# warum:`), which the card shows first; without one the command is refused and no card appears.
- The user can steer a working Orbi (2026-12-03, stress test): what they write into the direct chat reaches it once and stays queued so nothing is lost.
- Cleaner messages (2026-12-03, stress test): a group answer that only says there is nothing to say stays silent; a written-out `\\n` becomes a line break; a `botctl` text whose backticks or `$50` the shell would eat is refused before it runs.
- Cursor runs with an effort again (2026-12-03, stress test): `cursor-agent` no longer takes `model[effort=…]`, so the adapter uses the names of its own list (`gemini-4-neon-medium`).
- Files travel with delegations (2026-12-03, stress test): every Orbi has its own sandbox, so files and folders a brief or an answer names, and files shown with `botctl say --file`, are copied to the other Orbi and listed with their new path ([ADR 14](adr/0014-durable-delegations.md)). An answer keeps what was sent with `say` and the final text.
- A direct-chat text that ends with a question is refused once (`question_needs_a_card`): questions are cards (2026-12-03, stress test).
- Modules for `[first run]`, `[group]`, `[agent]` and `[task done]` come with the turn; a first run without a question card gets one more turn (2026-12-03, stress test).
- Onboarding always runs on the program's small model (2026-12-03, maintainer's order): first run, the answers to its questions and the introductions of a group use Haiku, Luna or what is comparable; the Orbi's own model stays.
- New groups introduce themselves (2026-12-03, maintainer's "neue gruppen sich immer kurz vorstellen und paar fragen stellen"): one sentence per member, then the lead's first questions. Orbis no longer answer mere thanks with `@`.
- Routines for a group (2026-12-03, maintainer's order, [ADR 21](adr/0021-group-routines.md)): a routine can start a discussion in a group of its Orbi ("Ziel"). It is background work: nothing in it waives an approval, and a working group refuses the run.
- Approval gaps closed (2026-12-03, [ADR 16](adr/0016-one-approval-per-request.md)): commands behind shell keywords, in `ssh` and in AppleScript are judged; publishing, paying and mailing from the command line, forced pushes, `gh repo delete`, foreign `DELETE` requests and (on the Mac) discarded Git changes ask; GUI scripts, shortcuts, transfers, subscriptions and publish buttons too. Normal `git push`, `gh pr create`, `scp` and `rsync` stay free.
- Security fixes (2026-12-03): Orbis can no longer use the Composio key or MCP header secrets through `botctl secret`/`browser login`; all recipient fields (also nested and unknown ones with an address) count when the server checks the user's words, and a plugin send without a recognised recipient always becomes a draft; draft cards list every other argument that is sent; more money words and amount fields ask; a first run never sends without a draft; a saved login is not filled in after a redirect to another site; Composio's wrapper tools (`COMPOSIO_*`) are refused.
- Server runtime fixes (2026-12-03): a broken hooks file, a background process or a long memory no longer stops an Orbi's runs; prompts reach the sandbox as separate arguments; status and model queries end after 30 seconds; a new Antigravity sign-in is done only when its login changed; signing in to or out of Claude Code keeps the settings in `.claude.json`.
- English UI shows no German written by the server (2026-12-02): fixed Orbi lines, group notices, pause, restart and limit lines, errors from sign-in and keys, and the live status sentences are translated in the page (`serverText`); German text without a known translation shows the English fallback in `germanError`. A dictation error appears next to the composer. A unit test reads the Rust sources, so a new untranslated line fails.
- Routines (2026-12-02): "Jetzt ausführen" in the routine card starts one run now (`POST /api/routines/:id/run`, trigger `manual`) without touching the schedule; refused with `routine_running` while a run is queued or running.
- A file an Orbi names is attached once even when two messages name it at the same time, and a changed file with the same name is shown again (2026-12-02).
- Group instruction and clear roles (2026-12-02, maintainer's order, [ADR 20](adr/0020-group-conversations.md)): a group can have an instruction ("Auftrag der Gruppe") that every member gets and that never replaces an approval; the live lines show who coordinates and who waits.
- Group conversations (2026-12-02, maintainer's order, [ADR 20](adr/0020-group-conversations.md)): without a mention all members answer at once, then answer each other one after the other; Orbis can name each other with `@`; a group has one model for all its members, apart from their direct chats.
- A server restart while a turn was still being prepared runs it again instead of reporting it as interrupted. Signing out tries every Orbi's home. The Mac app's own windows are English on a Mac that is not German.
- Model picker (2026-12-02, maintainer's screenshot and "zeig unten nur den modellnamen"): title "Modelle", groups by maker (Anthropic, OpenAI, Google, Cursor) with the makers' logos (Simple Icons, CC0), no search field, older models folded, Cursor shows only "Auto" (and the chosen model), a limit hint under the top level. The chat bar's button shows only logo and model name.
- Orbi hover (2026-12-02, maintainer's "es soll nur der orbi grau werden"): the edit hover in the panel greys the drawn figure itself, for every form and group, without a round field. Group figures in the search keep their real size.
- Every Orbi may manage the team (2026-12-02, maintainer's "mach diese einstellung mit darf andere steuern weg das dürfen sie immer"): the switch and `canManage` are gone; an Orbi still never changes itself, deletes the primary Orbi or moves the primary role.
- Orbi editor, approvals and errors (2026-12-02, maintainer's "die bearbeiten seite bitte so wie die erstellen seite … form und farbe weg als schrift und modell auch … raus"): editing and creating look the same, without a model row and without headings; the figures fill three rows inside their column and the chosen colour is always marked. Freigaben is one field ("Vorher fragen bei"). A failed run names its real reason (for example a model that is not in the plan) instead of a missing connection. Ubuntu's nightly updates no longer restart `orbitbotd`. Switching chats has one fade instead of two, and settings fade in on the first open too.
- Plugins page (2026-12-02, maintainer's "verbunden soll bei plugins nen eigener tab sein und eigener mcp nen plus"): tabs Plugins and Verbunden (accounts and own MCP servers), "+" beside them adds an MCP server. The short reply length is called "Kürzer".
- HeroUI Pro redesign (2026-12-01, maintainer's order, [ADR 19](adr/0019-heroui-pro-rebuild.md)): the whole web UI takes the HeroUI default theme (light and dark, blue accent, Orbi colours stay on bubbles); buttons, menus and keys use the HeroUI button, popover and menu look; the HeroUI Pro components are rebuilt 1:1 as `core/<name>.{js,css}` without React or Tailwind; `/gallery/components.html` in `tests/web/gallery/server.mjs` shows each one in every state next to the HeroUI reference.
- One card for every question (2026-12-01, maintainer's "diese karte als freigabe karte bauen am besten für alle karten … so das orbis zu allem mit ner karte fragen können"): question cards, approvals and handoffs use one card (`core/approval-card.js`, the anatomy, states and keys of the HeroUI Pro Approval Card rebuilt without React). Orbis build it with `botctl question`: 2–9 options with descriptions, multiple choice plus a typed answer, yes/no cards, text-only questions, no-skip questions, up to 10 questions in one card to click through (keys 1–9, Enter, ⌘ Enter). Approvals stay click-only, and a card answer never counts as the user's own words when the server decides whether an approval card can be skipped ([ADR 18](adr/0018-one-card-for-every-question.md)). Card gallery: `node tests/web/gallery/server.mjs`, then `/gallery/`.
- Real previews in the chat (2026-12-01, maintainer's "mach überall richtige vorschauen … und mach das der orbi das immer richtig macht"): videos as a player with their first frame (kept playing across re-renders), audio as a player, PDFs as a card that opens them, text files with their first lines; attachments answer byte ranges (`206`), so Safari and the Mac app play videos. Safety net: an Orbi message that names an image, video, audio or PDF only as a path chip gets that file attached right below it (from the Mac or the sandbox).
- English UI (2026-12-01, maintainer's "mach das der englisch einsteller in den einstellungen funktioniert"): Settings → Language switches the whole app (`core/i18n.js`, `t(de, en)`), reloading it once; fixed server lines (sign-out, stopped, limit) are shown in English. Model picker: no "Automatisch", Google only Neon, Antigravity levels as efforts.
- Orbis show their results in the chat (2026-12-01, maintainer's "mach das er all sowas immer in den chat schicken kann"): `botctl say --file PATH` uploads a file from the sandbox and shows it in the chat (images, videos and audio play there); the prompts make Orbis send everything viewable they make, never only a path.
- The server renews logins (2026-12-01, maintainer's "Ja, bauen", [ADR 17](adr/0017-server-renews-logins.md)): Claude Code and Codex logins are renewed in the login home before an Orbi would, with the account checked at the provider, and handed to every Orbi; no more Orbis signed out because another one renewed.
- Repository tidy-up before the full code review (2026-12-01, maintainer's order "sortiere tests und alles alte aus das wir nur die aktuelle app haben"): finished step plans, reports and research moved to `docs/history`; the reviewed audit and option screenshots in `design/audit` and `design/optionen` and their generator scripts removed (Git history keeps them); the web end-to-end specs are named by topic instead of by usability round, and each spec file now creates the Orbis it needs. Four tests that failed or flaked on macOS are fixed: the two `setsid` tests use Perl's `POSIX::setsid` (macOS has no `setsid` tool), the test HTTP client keeps an early answer after a reset socket, and the Mac instance-lock test waits for forked children to drop the lock.
- Profile menu and dialogs (2026-12-01, maintainer's order "mach in das ausklapp menü mehr punkte rein aber nur so 4-6 wichtige und das eigener mcp fenster lässt sich nicht schließen"): the profile menu lists Programme, Skills, Nutzung, Darstellung and Einstellungen. Every dialog, forms included, closes on a click beside it; a form with typed input first asks "Eingaben verwerfen?".
- One approval per request (2026-12-01, maintainer's order "immer nur höchstens eine anfrage … und wenn ich es eh gesagt hab garnicht", [ADR 16](adr/0016-one-approval-per-request.md)): an allowed card covers later actions with the same reason until the user writes again (not money, not risky Mac GUI actions, never background work); "lösche alles aus 1" covers the full paths the Orbi listed right before; the prompts make Orbis bundle all risky steps into one card.
- Routines page removed, Skills moved into Settings (2026-12-01, maintainer's order "entferne die routinen page und mach skills in die einstellungen und mach es wieder nen ausklappmenü aber nen cleanes"): the global hub page (`hub.js`/`hub.css`) and the always-visible sidebar block `#sbNav` are gone; routines stay per Orbi (Orbi menu → Routinen) and in search. Skills is a settings page (group OrbitBot, after Personalisierung) with one row per skill, "Skill hinzufügen" and an empty state; the editor dialog lives in `skills.js`. Settings and Skills open from the profile menu (profile row, separator, two menu rows, chevron on the profile button). Search lost "Alle Routinen"; "Skills" and "+ Neu → Skill" lead to the settings page and the editor. The `orbit:open-hub` event is removed.
- Model picker without descriptions (2026-12-01, maintainer's order "mach die beschreibungen bei den modellen weg und mach alle nicht akutellen modelle unter alte modelle eingeklaptt"): rows show names only; per model family only the newest version is on top, every older one is folded under "Alte Modelle" (open when the chosen model is an old one). Search still finds every model.
- Programme and Plugins split (2026-12-01, maintainer's order "mach programme nen getrennter tab von plugins, nen eigener server eigener mcp und nen wie system bei dem dark mode slider einfach system"): Einstellungen has its own page Programme and a page Plugins with the tabs Plugins and Eigene MCP (the page Anbieter is gone; old links to it still land right); the theme choice says System instead of "Wie das Gerät".
- Clarity before Figma 1:1 (2026-11-30/12-01, maintainer's order, [ADR 15](adr/0015-clarity-before-figma.md), UI audit report): six rounds of a "dumbest possible user" test and their fixes. One settings page "Anbieter" for every connection (programs with one main action, Abmelden and an own key; Composio in visible steps; own MCP servers with the new `GET /api/mcp`), used by setup too; "Jetzt anmelden" on a signed-out chat card. The model is chosen only through the chat's picker; name and job only in the profile; "Computer pro Orbi" removed; Routinen and Skills in the sidebar; a routine form for new and change; destructive actions red, grouped and confirmed with what is lost; "Arbeitsrechner" for an Orbi's own machine; plain words in settings, setup and the Mac connect window (Server-Adresse, port under Erweitert). Deviations from Figma: the Anbieter page replaces the Plugins page and the Programme section, the Orbi menu has a delete submenu, the editors have no delete or model controls, the sidebar has a Routinen/Skills block, the profile menu only Profil and Einstellungen. Dialogs keep Tab inside in WebKit, close on Escape from anywhere and ignore the second click of the opening double click. Web tests run with a throwaway HOME and fake programs (`tests/web/fixtures/bin`); `docs/deploy.md` signs in from the app.
- Durable delegations between Orbis (2026-11-30, maintainer's order "harte Übergaben",
  [ADR 14](adr/0014-durable-delegations.md)): `botctl ask` is a SQLite row that ends exactly once
  and reaches the asker exactly once, in the chat it came from (also a group). A free Orbi answers
  within `ASK_WAIT_SECS` (90 s), otherwise the answer comes as one `[task done]`; a retried
  `botctl` finds the same delegation; stop, deletion, pause, restart and expiry always end it with
  a clear answer; silence does not wake the asker; errors arrive as failures; `say` in an
  `[agent]` turn is the answer; chains stop at depth 4 and six asks per pair and task. New:
  `botctl ask --status N`, `botctl delegations`, `GET /api/delegations`, `GET /api/orbi/delegations[/:id]`;
  `POST /api/orbi/ask` returns JSON. A 300-delegation endurance test covers cycles, stops and a restart.
- Long tasks with delegations (2026-11-30): the task note is kept while the Orbi's own delegations
  are open; an `[agent]` turn has the delegation's own note and runs in a separate harness session
  (`peer_session_id`), so delegated work never clears or grows the Orbi's own task.
- Provider usage limits (2026-11-30): a Codex, Claude Code, Cursor or Antigravity usage or rate limit
  pauses the Orbi until the named time (else 15/30/60 min) with one calm line instead of a red
  bubble, then continues from the task note; open delegations stay open and their askers are told.
  "session limit" is no longer read as the end of the context window.
- Prompts: `uebergaben.md` rewritten with the real commands (short questions vs. long jobs, no
  waiting, status via `botctl delegations`), `[agent]` turns no longer announce with `botctl say`,
  invented tools (`run_task`, `subagent_id`) removed.

- Orbi forms are centred (2026-11-30, maintainer's order): every form is placed by its measured middle and the widest ones (Sunee, Kirby, Dosi) are scaled to fit the box, in one table in `core/orbi.js`; group stacks fill their box for one, two or three members. A unit test checks all forms at 16, 36 and 100 px.
- Mentions, round 3 follow-up (2026-11-30, maintainer's order): the `@` suggestion menu shows plain rows (orb and name) again instead of pills; a plain Orbi name becomes a pill only on its first occurrence per Orbi per message (`@Name` always stays one); less space between a pill and punctuation; the composer layer follows the field's final scroll; Orbis are told to mention another Orbi at most once or twice per message.
- Orbi-to-Orbi traffic is one quiet line (2026-11-30, maintainer's order): "Nachricht gesendet an" / "Nachricht erhalten von" plus the Orbi's mention pill, content never shown; the asking Orbi's chat now stores a `sent` message (`botctl ask`). One mention pill (Orbi-colour tint, orb, name) everywhere: your messages, the Orbi's `@Name` and plain exact names (not in code or links), the suggestion list and the typed mention in the field (orb over the `@`).
- Connect cards carry on by themselves (2026-11-30, maintainer's order): once the sign-in is finished the card turns "verbunden" and the Orbi that asked is woken once with a hidden "[event] <Plugin> ist jetzt verbunden …" (no chat bubble) that tells it to check the connection with one harmless read call, tell the user in one short sentence whether it works, then continue; the run itself shows the normal working state; a failed, expired or dismissed card wakes nobody.
- Card answers are invisible (2026-11-30, maintainer's order): answering a question or handoff card (single, grouped, free text) no longer adds a chat message; the server marks it `cardAnswer:true`, the Orbi still gets it as a turn, and the card shows its answered state. The message is left out of history, live events, chat-list preview and search.
- The proactive check-in is invisible (2026-11-30, maintainer's order): no "Check-in" line in the chat, history, search or live events, and no working animation, status phrase or dot while it thinks; only what the Orbi says or asks appears, as a normal message.
- Segmented-control slider (2026-11-30): glides place and width instead of scaling (the round ends no longer squash), 240 ms instead of 340 ms, and a rebuilt control gets its slider before the next paint.
- Plugins are shared by every Orbi (2026-11-30, maintainer's order): the "Orbi für neue Verbindungen" picker, the per-plugin Orbi access lists and `GET`/`PUT /api/plugins/:slug/orbis` are gone, `botId` on `POST /api/plugins/:slug/connect` is ignored, and a migration drops the stored `plugin_orbis` row. Approval rules and risk checks for plugin tools are unchanged.
- Round 3 (2026-11-30), checked in WebKit like the Mac app: one custom dropdown replaces every
  native `<select>` (no macOS popup look); switches and every segmented-control slider glide
  instead of jumping after a re-render; one danger style and one confirm for every delete; one
  primary button size in the setup and the Mac start window; programs and routines as grouped lists
  with one expandable-row look; one model picker (`core/model-picker.js`) in the chat, the Orbi
  editor and the settings, the default model under Arbeitsumgebung, Nutzung is statistics only;
  the group avatar is the stacked members everywhere; the chat header pill opens the right panel
  for Orbis and groups (groups get a members panel), the menu sits behind "…" and right-click;
  the sidebar highlight also glides between pinned tiles and rows; e2e tests run in Chromium and WebKit.
- Round 3 (2026-11-30), local only. What the Mac app (WebKit) showed:
  - One dropdown: `<orbit-dropdown>` (`dropdown()`, `dropdownHtml()` in `core/ui.js`) replaces every native
    `<select>` (settings, Tresor, Orbi editor, plugins, emoji picker). It opens the one menu look and has full keyboard
    support.
  - Moving parts glide again: switch knobs and segmented-control sliders played no transition because screens are
    rebuilt with `innerHTML`. `core/slider.js` remembers them across a rebuild and replays the move. The routine
    switches in the Orbi panel and the Routinen page move at once. Orbi editor, group editor and the setup choices
    patch their marks in place.
  - One segmented control look (glass track, raised slider, 32 px, no weight change on selection); one disclosure look
    (`<details>` with a turning chevron and a soft open and close); Orbi delete button in the dialog footer.
  - One size per role: every onboarding button is the large primary button ("Los geht's", "Weiter", "Zum Chat"; the Mac
    window too); every delete is the danger button (rows, dialogs, Composio, plugins) and asks first, also removing a
    Sicherheit rule; the Mac launcher's small button is the 24 px `.btn.small`.
  - One of each: the Programme list is one grouped card and its expandable rows share the one chevron (`.expander`) with the
    routine rows; routines look and open the same in the Orbi panel and on the Routinen page; the Mac status is a row in the
    Computer card; the group avatar is its member Orbis, stacked, everywhere; the header pill opens the right panel for an
    Orbi and for a group (a group's panel lists its members) and the menu is behind "…" and the right click; the model
    is chosen with ONE picker (`core/model-picker.js`: tabs per program, search, list) in the chat bar, the Orbi editor and
    the settings; Nutzung is statistics only, "Standardmodell" sits next to "Standardprogramm" on Arbeitsumgebung (the API
    is unchanged); the list filter sits in the title row on Plugins and Routinen/Skills; ONE selection highlight in the
    sidebar glides between a pinned tile and a list row; small controls in cards use the same focus ring offset as
    everywhere else; one link look.
  - Tests run in WebKit as well (`webkit` project in `playwright.config.js`).
- Names (2026-11-30, [ADR 13](adr/0013-english-names.md)): identifiers, file names, CSS classes,
  element ids, `data-` attributes and keyframes are English in Rust, JavaScript, CSS, HTML and the
  tests (`ladeRing` → `loadingRing`, `st-zeile` → `st-row`, `core/schieber.js` → `core/slider.js`,
  `ziehen.html` → `drag-helper.html`, `RiskReason::Geld` → `Money`). Nothing stored or sent
  changed: API, JSON, database, storage keys, the risk reasons on the wire and the Figma tokens keep
  their names. The UI looks the same.
- Round 2 (2026-11-30), local only. Everything left open or proposed in the app audit is done
  except what needs a new dependency or a Mac.
  - Removed: the Pi program ([ADR 10](adr/0010-remove-pi.md)): adapter, lists, logo, OpenRouter key
    entry, sandbox install steps and docs. Orbis that used Pi move to Claude Code once at start;
    an old `DEFAULT_HARNESS=pi` logs a warning and uses Claude Code. Tests that used the fake Pi
    now run on a fake Claude Code (`fake_claude.sh`); the model-list tests use `fake_codex.sh`.
    No test coverage was dropped.
  - No default name ([ADR 11](adr/0011-no-default-name.md)): `USER_NAME` is empty. The maintainer's first name, formerly in the
    prompts and in generated text, is now a `{{USER}}` placeholder; without a name the Orbis say "der Nutzer"
    and the UI shows nothing name-specific. The wording change is in `share/prompts/SOURCES.md`.
    The prompt library is copied with the name filled in to `DATA_DIR/prompts`, which Docker
    mounts and SSH computers receive; existing sandbox containers are recreated once.
  - Safer approvals ([ADR 12](adr/0012-no-always-allow-for-risky-reasons.md)): no "Immer erlauben"
    for money, permanent deletion, messages in the user's name, publishing and account or security
    settings. The server answers `400 allow_rule_not_possible`, the card and the rule form do not
    offer it, old allow rules for these reasons were deleted once and are ignored. Ask rules stay.
  - API: every error is `{error, code}`; failures of plugins, Composio and the network are 502/504
    instead of 400; events carry ids and a reconnect replays up to 500 missed events
    (`Last-Event-ID`, else `resync`); group chat history pages with `?before=&limit=` and groups
    have `unread`; the Orbi view has `takeover`; `GET /api/bots/:id/task` is gone (the Orbi view
    has `task`); `botctl screen key|type` asks the server for every program; wrong webhook keys
    are limited to 10 a minute per routine (429); an Orbi that waits for an answer lends its run
    slot (works with `MAX_CONCURRENT_RUNS=1`); `RUN_TIMEOUT_MINUTES` continues a task at most three
    times; the model-list containers run with the sandbox limits.
  - Web UI: one dialog (`modal()`) and one menu (`placePop()`, one `.pop` look, submenus and one
    keyboard handler); the vault form is built from the standard dialog and field parts; every
    segmented control, tab bar and pill group uses the same moving slider, and tab bars take
    arrow, Home and End keys; the sidebar and panel toggles and the slider, progress bar and
    switch move with `transform` only (compositor); the task dialog nothing opened is removed;
    wait states use the shared ring and bar; one avatar palette, one pop entrance, tabular
    numbers, focus rings everywhere; about 330 dead CSS rules and `heroui-teile.css` are gone;
    error messages are chosen by `code`; the approval card and the rule form offer no "Immer
    erlauben" for the five risky reasons; the Computer dialog follows the server's `takeover`.
  - Mac app: one app at a time (lock file); light, dark or system theme follows OrbitBot's
    setting; the Mac window uses the server UI's tokens and field look; the permission helper's
    steps use the same gliding slider; background programs started with `mac run` keep running;
    the screens of several monitors can be listed and shot.
  - Docs and checks: `npm run check:docs` (`.github/scripts/check-md-links.sh`, plain bash) checks
    every relative and `#heading` link in the Markdown files; it runs in `npm run check` and in the
    CI `shell` job. `check:shell` also covers `.github/scripts`.
  - Also done in round 2: database writes return errors (500 `internal`, no panic); overwriting an
    existing file on the Mac asks first (`>`, `>|`, `tee`, `cp`, `mv`, `install`, `curl -o`,
    `wget -O`, `sed -i`, `dd of=`, `truncate`, `rsync`/`ditto`, `push --overwrite`; it follows a
    literal `cd`, strips wrappers like `nohup`/`timeout`/`sudo` and reads `sh -c`), and `curl -O`,
    `ln -f`, `unzip -o`, `tar -x` and `find -exec` writers always ask; a deletion or upload that
    also names a secrets path gets its own card; risky Mac GUI actions always ask.
  - Still open: a few small width and offset animations that have no transform equivalent (header
    pill, sidebar plugin pill, setup dots, the sidebar card's own width); where `orbicore.js`
    comes from (ADR 2); the overwrite check does not read `git checkout`/`git restore`, scripts run
    as `sh script.sh`, or a failed `cd` before `;`; the Mac window is not checked against Figma;
    checks that need the Mac by hand (tunnel, single-instance, theme) and real accounts.

- Full app audit (2026-11-29), all findings fixed except the ones listed under "Open at that time".
  - Security: an Orbi can no longer replace sandbox files (`passwd`, `group`) with links to
    server files (sandbox layout 4 recreates old containers); a draft's delivery must be a
    real message tool and is rebuilt from the card; GUI actions that delete for good now need a
    card; `botctl secret run` has an output and time cap; plugin command servers do not inherit
    the daemon's secrets; the uninstaller deletes the service account only if the installer
    created it; the Mac `sshd` mask applies only to the root login.
  - Server: writes from another website are refused (403); every error is JSON `{error}`;
    approval and question answers are not lost when a request is cut off; stop and pause work
    before the run registers; blocking calls no longer stall the async threads; a panic in the
    queue or the scheduler no longer leaves an Orbi "working"; Orbi-writable files are read
    without following links; log lines read `LEVEL subsystem: text`; one shared text/base64/hex
    helper; the Orbi prompt no longer claims the Mac is always connected and uses the
    configured user name; `botctl` exits 1 for unknown commands; the right panel accepts
    300–520 px like the UI.
  - Settings: "Gemeinsame Anweisungen" are your own text in `DATA_DIR/INSTRUCTIONS.md`
    (empty by default, last section of every Orbi's prompt). "Proaktiv" is one switch with fixed
    check-in slots every two hours from 08:00 to 20:00 (`PUT /api/checkin` takes only
    `{enabled}`). Tresor is its own tab with the Composio key card; settings fields have one width.
  - Web UI: failures show a red error pill again (only errors; "Kopiert"/"Gespeichert" stay
    gone); after the live stream reconnects the app reloads its state instead of the page;
    the plugin access menu works; the vault keeps a typed secret when saving fails; no double
    groups, lost attachments or stuck "wird geladen"; "Chat leeren" asks first; one wording per
    action. Settings: no "Live-Bildschirm", "Offene Freigaben", "Verwalten", "Gedächtnis" or
    accent colour; Composio is not in the plugin list and its key card (no field once a key
    is set, official logo) lives on the Tresor tab; Darstellung offers the light or dark app
    icon in the Mac app. `npm run lint` is clean and runs in CI.
  - Mac app: the SSH tunnel is watched and restarted; connecting can be cancelled; screenshots
    use point resolution; every app-created server keeps its own port and key; a changed host
    key can be accepted on purpose; the app icon can be light or dark.
  - Design and accessibility: dialogs trap focus and return it; question-card focus is visible;
    reduced motion is honoured everywhere; durations come from the motion tokens; the
    onboarding skeleton no longer shimmers; icons and tokens of the Mac window match the server UI.
  - Docs and CI: one list of required checks (CONTRIBUTING, AGENTS.md, PR template,
    `package.json`, CI); new CI jobs for the macOS app, shell scripts and Rust 1.90;
    `npm run check:shell` and `check:mac`; macOS build steps with the two bundled files that
    are not in Git; "Adding a harness" checklist; dated notes on ADR 1, 3, 4, 5 and 7; ADR 2
    lists the ADR 7, 8 and 9 adoptions; `api.md` documents every route and the error table;
    a Biome rule for undeclared variables.
  - Open at that time (settled in round 2 above): Pi status, the shipped `USER_NAME`, machine-readable
    error codes, layout animations, one menu look and the vault dialog rebuild.

- Approval card: compact, an icon and a plain title per reason ("Romy will etwas endgültig
  löschen"), the exact action right below, "Immer erlauben" as a real button. The chat stays
  pinned to the bottom (WebKit lost the position on every rebuild) unless you scroll far back.

- Step 5, Orbis control the Mac ([ADR 9](adr/0009-orbi-controls-the-mac.md)): the app adds a
  reverse forward of its bridge socket to its SSH tunnel; `botctl mac run|pull|push|ui` go
  through `/api/orbi/mac/*` and `crates/approvals` to the Mac. Always on while the app is
  connected; cards only for sending in the user's name, buying or paying, permanent deletion
  and account or security settings. GUI control through the bundled Cua Driver 0.59.5 (MIT).
  The right panel shows "Dein Mac: verbunden". The Orbi's prompt names its program and model.

- Model picker in the chat bar, left of the microphone: one tab with the colored logo per
  connected program, search, the newest model of every name on top ("Automatisch" first) and
  all older ones folded under "Ältere Modelle". Picking a model (or another program) saves it
  on the Orbi (`PATCH /api/bots/:id`). Grouping lives in `core/models.js` (unit-tested).

- Setup polish: one row of progress dots from the app's server window through every server
  step; the Orbis keep fixed places beside the content in both windows (no fly-in, no
  rearranging per step); steps fade out and in instead of crossing; much shorter texts; a
  curtain hides the app until the setup is shown; the setup window is dark like the server UI.
  "Alle erlauben" asks top to bottom and waits for each answer: notifications, open at login,
  then screen recording and accessibility through System Settings only (no second macOS prompt).
  The server picks up the programs and the browser as soon as the background install has them.

- Simpler setup: after the server address the app's installer finishes its quick part in
  seconds and the setup goes on with name, Mac permissions and the first Orbi while the
  server installs Docker, the programs, the Linux desktop and speech input in the background
  (`orbitbot-setup` unit, `GET /api/setup`). A short "Dein Server wird fertig eingerichtet"
  step waits only before programs and plugins; the first Orbi is created at the end with the
  chosen program. The separate speech step is gone: the installer builds speech input itself
  and picks the model by server size (Parakeet TDT 0.6B v3 int8 on a normal VPS, full
  precision on large ones, Whisper base int8 on small ones).
- Live screen: Docker sandboxes run a full XFCE Linux desktop (panel, file manager, terminal,
  browser) instead of a bare Openbox screen. New sandbox packages: xfce4 (GPL-2.0 and
  LGPL-2.0), xfce4-terminal (GPL-2.0), dbus-x11 (GPL-2.0 / AFL-2.1), adwaita-icon-theme
  (LGPL-3.0 / CC-BY-SA-3.0), fonts-dejavu-core (Bitstream Vera license).

- Sign-in fixes: the sign-in dialog opens above the setup (it was hidden behind it), opens the
  sign-in page by itself and shows a waiting Orbi until the program is signed in; one click on
  a program tile signs in, installs or picks the standard; the setup installs missing programs
  by itself; an open login of the same program is replaced and every login ends after 15
  minutes. Pi is no longer installed or offered (it stays as the test harness only).
- Program sign-in: real status from the programs (`claude auth status`, `codex login status`,
  `cursor-agent status`) plus failed runs, shown as "Angemeldet" / "Anmeldung abgelaufen" in
  Settings → Arbeitsumgebung and the setup; "Anmelden" runs the login in the app (link, device
  code or code field) and shares the new login with all Orbis of that program. Antigravity signs
  in the same way. "Alle Programme installieren oder aktualisieren" rebuilds the Orbi image (or
  installs missing programs on a local computer) without a restart.
- Profile avatar colour and font (Figma 05.01).
- Mac app: "Neuen Server einrichten" installs OrbitBot on a fresh Ubuntu 24.04 server with
  only its IP address and root password (used once, never stored): own SSH key, bundled
  static Linux package, installer progress in the app, then the normal setup. The installer
  installs from the package without compiling and can start the service (`--start`);
  `uninstall-server.sh` removes OrbitBot again. The tunnel closes on quit and falls back to a
  free local port. The setup window follows Figma 06.02/06.06–06.08.
- Web UI rebuilt 1:1 from the Figma page "Orbit · App 1:1" (ADR 8): Figma tokens in light and
  dark, bundled Inter (OFL 1.1), window bar and floating sidebar, shared building blocks,
  Lucide icons and Figma brand logos; chat, cards, menus, search, sidebar, Orbi editor,
  panel, computer, skills, routines, settings, plugin store and setup follow their frames.
  Maintainer changes on top: no glow in the setup or the Mac connect window, plain
  schedules instead of cron (routines and check-in), no ids, slugs, JSON or English errors
  in the UI, a new sidebar footer with a sliding "Plugins" button. Plugin tools can be set
  to "Erlaubt" / "Immer fragen" per tool (approval rules). New OrbitBot app icon (light).
  `WEB_DIR` serves UI files from disk for development. Default sidebar width is 336.
- Web UI: Settings → Plugins rebuilt as the Figma 07 store (`plugins.js`/`.css`): Alle and
  Verbunden, suggestions, category pills, one-click connect with browser sign-in and status
  polling, detail page with accounts, tool access and per-Orbi switches, own MCP server
  dialog, Composio key card. The setup's plugin step (Figma 04) asks for the Composio key with
  a link to Composio, then shows "Was nutzt du?" one-click tiles; the duplicate key field in
  the services step is gone. Plugin logos may load over HTTPS (`img-src`).
- Plugin store categories follow Figma 07: Nachrichten, Planung, Dateien, Wissen, Entwicklung,
  Design, Musik (decided 2026-11-26). Plugins without a match show only under "Alle".
- Plugin store backend for the app (Orbit design, Figma 07 and setup step 6): Composio key
  setup that checks the key before saving it and links to where it is created, one-click
  connect without a chat card, status polling for the browser sign-in, reuse of existing
  auth configs, "needs its own app" errors, store filters (category, connected, paging),
  suggestions, plugin detail with accounts, tool access ("allowed"/"ask") and which Orbis
  may use a plugin (enforced for Orbi list, connect and run), and per-plugin disconnect.
  Fix: accounts without `user_id` in Composio responses are no longer hidden. A pasted
  `COMPOSIO_API_KEY=…` line is accepted, tool lists follow Composio's pages (Outlook has
  300+ tools), and Composio read tools such as `OUTLOOK_GET_MESSAGE` are no longer treated
  as sending a message. Verified live with Outlook (connect, status, read). No new
  dependency.
- Step 4: the web UI and OrbitBot.app rebuilt on the old Orbit app's screens (ADR 7):
  sidebar with pins and live dots, right-click menus, Orbi and group editors, right panel
  (Übersicht, Aktivität, Dateien, Gedächtnis, Routinen, Computer), chat with markdown,
  replies, reactions, attachments and model picker, seven settings pages, ⌘K search,
  routines with editor, run history and webhooks, a routines/skills overview, first-run
  setup and a light theme. One shared live event stream in `core/app.js`; the legacy UI is
  removed. Server additions: settings, Orbi looks, shared instructions, clear chat, replies,
  reactions, global search, usage, attachments, `GET /api/bots/:id/memory`, `tz` in
  `/api/state`, `lastMessageAt` on Orbis and groups, nullable pins and `setupDone`
  (first greetings wait for setup; existing installations count as set up). Work-log
  entries, previews and search no longer show routine webhook payloads, and a payload can
  no longer close its untrusted-data wrapper. The Mac app may call a fixed, port-checked
  allowlist of app commands from the server UI. Security review fixes: message ids are never
  reused after a clear and restart, group attachments reach each member, a busy group chat
  cannot be cleared, search narrows in SQL, attachment reads resist symlink swaps, and the
  Mac window allows only `about:blank` among special pages. No new dependency.
- `orbitbotd` server: Orbis on Claude Code, Codex or Pi, SQLite, per-Orbi queues,
  SSE, routines, Orbi-to-Orbi messages, choice cards and restart recovery.
- `botctl` CLI for the Orbis, including headless browser and approvals.
- Orbit's approval rules ported to `crates/approvals`, enforced through harness hooks.
- Prompt library from Orbit's system prompt: `share/prompts/CORE.md` plus on-demand modules.
- Cursor and Antigravity adapters alongside Claude Code, Codex and Pi.
- Computer: local development, one Docker sandbox per Orbi, or SSH.
- Global run concurrency cap, per-sandbox CPU/memory limits and reliable process-tree stop.
- SSH memory editing and a reverse Unix-socket tunnel per run.
- Deploy scripts and guide for Ubuntu 24.04 or newer, including backup and restore.
- Replaced the read-only gateway demo with a bundled web UI (first version, Claude Code only) on the live API.
- Outbound emails and messages use editable draft cards unless the user explicitly requested that exact send in the current turn; routine, peer and other background turns always draft. Only the user's user-route action sends a card. No new dependency for this item.
- Encrypted shared vault in SQLite with write-only API/UI, secure form cards, environment injection, browser login, TOTP and masking in messages, cards, harness output and logs. The generated `DATA_DIR/vault.key` (mode 0600) is covered by the existing data backup; `ORBITBOT_VAULT_KEY` can supply it instead. New crates: `chacha20poly1305` 0.10.1 (Apache-2.0 OR MIT), `hmac` 0.12.1 (MIT OR Apache-2.0), `sha1` 0.10.7 (MIT OR Apache-2.0). No new binary or vendored asset.
- Plugins through Composio v3.1 with installation-scoped accounts, managed-auth connect cards, seven German categories, tool search/execute and draft/approval enforcement. Composio tools without an account omit the optional connected-account id. Custom remote-HTTPS and command MCP servers run through the daemon; HTTP header values are vault references. Header lists are optional, MCP tool failures reach `botctl` as failures, and the form shows only fields for the selected server kind. Missing or invalid Composio keys leave the setup form and custom MCP servers available; other provider errors still surface. New crate: `reqwest` 0.12.28 with blocking JSON and rustls (Apache-2.0 OR MIT). No new binary or vendored asset.
- Long tasks use normal runs with no default time limit, live task notes (`goal/done/next`), stop/pause/resume and continuation after context limits or restart without replaying the original request. No new dependency.
- Live VNC screen and takeover for Docker sandboxes and SSH Macs, with noVNC in the web UI and `botctl screen` control. Takeover keeps the desktop alive, works while idle, resumes only once and leaves stop authoritative. Screens use same-origin upgrades, dedicated on-demand Mac connections and view-only mode by default; VNC credentials are not stored. New vendored asset: noVNC 1.6.0 (MPL-2.0; bundled third-party notices included). New transitive crates from Axum WebSocket support: `tungstenite` (MIT OR Apache-2.0), `tokio-tungstenite` (MIT). New sandbox binaries: Xvfb (MIT/X11), Openbox (GPL-2.0), x11vnc (GPL-2.0), socat (GPL-2.0), xdotool (BSD-3-Clause), ImageMagick (ImageMagick license).
- Native macOS app in `apps/macos`: Tauri 2/Rust shell, app-owned SSH tunnel, existing live interface, and a mode-0600 local Unix bridge for Mac screenshots and input. OrbitBot.app directly owns Screen Recording, Accessibility and microphone permissions; no SwiftUI, mock backend, `screencapture` or `cliclick`. New direct app crates: `tauri` 2.12.7 and `tauri-build` 2.7.6 (MIT OR Apache-2.0); existing `serde`/`serde_json` are reused. The existing Orbit mark supplies the app icon.
