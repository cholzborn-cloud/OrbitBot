# Tour

## Friday launch

Three links to check, one deadline. In this OrbitBot Web session, Romy coordinates the launch and
Kai checks a local copy of the site. Both use scripted test programs. OrbitBot handles the group,
the handoff, the messages and the file. Nothing goes online.

### 1. Ask in the group

Open **Website launch**. Type `@Romy` to address one member. Leave out the mention to invite everyone.

> @Romy Make a launch checklist for Friday. Ask Kai to check the links.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/launch/brief-dark.png">
  <img src="assets/readme/launch/brief.png" alt="The Website launch group with Romy, Kai and Lio and the request ready to send." width="100%">
</picture>

### 2. Follow the handoff

Romy gives Kai the link check. Open the line between their names to see the request and the answer.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/launch/review-dark.png">
  <img src="assets/readme/launch/review.png" alt="Romy asks which of three links needs fixing. Kai reports that Pricing should point to /plans." width="100%">
</picture>

### 3. Bring the result back to the group

Select **Website launch** in the sidebar. Romy has attached the checklist and called out the broken link.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/launch/team-dark.png">
  <img src="assets/readme/launch/team.png" alt="The group conversation shows the handoff to Kai and the returned Markdown file." width="100%">
</picture>

### 4. Keep the checklist

Open **Launch checklist.md**. Two links work. Pricing still points to a missing page.
Choose **Download** to keep the file. [Read the downloaded copy](assets/readme/launch/checklist.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/launch/checklist-dark.png">
  <img src="assets/readme/launch/checklist.png" alt="Preview of the launch checklist. Change the Pricing link, retest all three links and ask before publishing." width="100%">
</picture>

The pictures above come from one session. The examples below show the interface with made-up data.

## More ways to use Orbis

- **Work as a team.** Chat with one Orbi or with a group of up to six. They ask each other for help and hand over work.
- **Get things done.** They research, write code and files, and use a browser. On a server and in the VM each has its
  own Linux computer.
- **Use your apps.** Gmail, calendars and many more connect through [Composio](https://composio.dev), with an API key of
  your own there, or through your own MCP servers.
- **Work without you.** Routines run on a schedule, from a webhook or when a mail arrives.
- **Remember.** Every Orbi keeps notes about you and its work. You can read and edit them.
- **Use your Mac.** While the Mac app is open, they can run commands and use files there. Seeing the screen and clicking
  need a permission from macOS. Calendar, Mail or Notes you connect under **Settings → Plugins → Mac**. The switch
  **Orbis may use this Mac** under **Settings → General** pauses all of it, and a log on the Mac notes every access: when
  and what kind, not the content.
- **Know what the others did.** Ask any Orbi about an order or a result of another one. It searches and shows it.
- **Dictate.** Speech becomes text on your server or, in the Mac app, on the Mac itself.
- **Stay sorted.** Right-click an Orbi to put it into a category in the sidebar.

## Good to know

- **Each Orbi has its own job.** Your main Orbi hands work out and brings the results together. Ask another one for something
  larger that is clearly not its job, and it says who does that. One click on the card passes the job on, or you
  let it do the job itself. Short questions every Orbi answers. With a single Orbi, or without a main Orbi, nothing changes.
- **How many work at once.** **Settings → General → Working at once** sets how many Orbis work at the same time; the others
  wait. OrbitBot recommends a number for the computer your Orbis run on and warns when yours is very high, but you can
  keep it. It counts right away, and nobody who is working is stopped.
- **Files in the chat.** A document, picture, sound or video an Orbi made comes as a card in the chat and stands on the
  right with the files of the chat. If it lies on your Mac, a click in the Mac app opens the original, not a copy; a few old formats are
  only shown in Finder. A browser cannot open such a file and says so. Scripts, plain text and
  files that are only mentioned stay a small chip.
- **Storage.** What is yours on the Mac stays there. An Orbi can move a large finished file, up to 20 GB, to
  `OrbitBot/<name of the Orbi>` in your home folder. Its own copy goes only after the Mac has confirmed the file, and a Mac
  that is off gets it later. Temporary files stay until space runs short.
- **The right side.** **Activity** shows the Orbi's job, its computer and its browser. **Library** holds the files of the
  chat, by day, with a search. The button beside the tabs sorts by date, name, kind or size and filters by time and kind.
- **Apps of your Mac.** **Settings → Plugins → Mac** lists eight apps by Apple: Calendar, Reminders, Contacts, Mail, Notes,
  Messages, Photos and Music. Orbis can use other apps too; macOS asks the first time.

## Routines that only speak up when it matters

Write any of these to an Orbi. It sets things up in the chat.

- **Quiet until there is news.** "Check this page every morning and tell me only when the price changes." A run
  with nothing new writes nothing and stands in the routine's history.
- **A look before the model runs.** "Look every hour whether there is a new release, without using my limit
  when there is none." The Orbi writes a small script that only looks. You can read it in the routine and switch it off.
- **A model of its own.** "Use Haiku for the daily weather routine." The chat keeps its model.
- **Hand the result on.** "Every Monday, look for offers and pass the result to Bea to check them." Up to three
  Orbis, one after the other.
- **Follow-ups.** "Remind me on Friday if the landlord has not answered." With **Proactive** switched on, your main
  Orbi also speaks up by itself between 8:00 and 21:00: when something is open, when two appointments overlap or
  something runs out tomorrow, when a mail with a question has no answer, and about half an hour before an appointment it
  knows of. After three such messages a day only appointments still come. It only looks, asks and reminds then, and
  **Reached out on its own** stands above the message.
- **What it looks at.** With Google Calendar and Gmail connected through Composio, the server looks twice a day at your main
  calendar and your mails, without a model. Other calendars of the account are not read that way. Other connected apps the
  Orbi looks at itself.
- **A tidier memory.** At night OrbitBot removes a line that stands twice in a row and finished steps from the work log.
  Under **Settings → Knowledge → Removed** you can bring them back for 30 days. The tidying goes off with **Proactive**
  under **Settings → General**.

## Approvals

Several steps that wait at the same time come on one card. You tick the ones to allow.

<img src="assets/readme/approval.png" alt="Three steps on one card and a purchase that wait for the user" width="49%"> <img src="assets/readme/modes.png" alt="The menu with the three approval modes: Ask, Auto and Allow everything" width="49%">

## Answers as cards

<img src="assets/readme/flights.png" alt="A card with flights to Lisbon" width="49%"> <img src="assets/readme/places.png" alt="A map card with places for dinner" width="49%">
<img src="assets/readme/shopping.png" alt="Gift ideas as product tiles" width="49%"> <img src="assets/readme/calendar.png" alt="A card with tomorrow's calendar" width="49%">
