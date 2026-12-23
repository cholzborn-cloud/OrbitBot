// The UI language (Settings → Sprache / Language): German or English. The server owns the setting
// (`language`); this browser remembers it so every module reads it at load, before its first
// render. A change stores the new language and reloads the page once (useLanguage).
// English is the default; a browser set to German starts in German (maintainer, 2026-12-16).
const KEY = 'orbit.lang';

/** The language to start in: the remembered one ('de' or 'en'), else the browser's (German for de-*, else English). */
export function pickLanguage(stored, browser) {
  if (stored === 'de' || stored === 'en') return stored;
  return String(browser || '').toLowerCase().startsWith('de') ? 'de' : 'en';
}

const remembered = () => { try { return localStorage.getItem(KEY); } catch { return null; } };

const own = pickLanguage(remembered(), navigator.language);
/** 'de' or 'en': the app's language, or for a moment the one a card is drawn in (speak). */
export let lang = own;
document.documentElement.lang = lang;

/** The fixed words on a card follow the language the user wrote in, not the app's: 'de' or 'en', anything else the
 *  app's language again. `lang`, `t` and serverText follow until the next call. */
export function speak(value) { lang = value === 'de' || value === 'en' ? value : own; }

const WORDS = {
  de: new Set('ich du der die das den ist sind nicht und oder ein eine einen für mit mir mich mein meine dein bitte wie was wo wann zeig such suche buch buche reservier heute morgen abend uhr tisch mal auf im am ob kannst gib mach'.split(' ')),
  en: new Set('i you the a an is are am not and or for with me my your please how what where when show find search book reserve today tonight tomorrow table can could to of on in at give make some any'.split(' ')),
};
/** The language of a message the user wrote, or null when it does not tell ("ok", "2"). */
export function detectLanguage(text) {
  const words = String(text || '').toLowerCase().match(/\p{L}+/gu) || [];
  const score = id => words.filter(word => WORDS[id].has(word)).length;
  const de = score('de') + (/[äöüß]/i.test(text || '') ? 2 : 0), en = score('en');
  return de === en ? null : de > en ? 'de' : 'en';
}

/** The text in the UI language: t('Speichern', 'Save'). Both texts are written out in place. */
export const t = (de, en) => (lang === 'en' ? en : de);

let reloading = false;
/** True once a new language is stored and the page is about to reload in it (screens skip a repaint and a toast in the old one). */
export const languageReloading = () => reloading;

/** Called with the server's `language`: a different one is remembered and the page reloads once.
 *  `null` (a new server, no language chosen yet) changes nothing: the page stays in its own language. */
export function useLanguage(value) {
  if (value !== 'de' && value !== 'en') return;
  const next = value;
  if (next === own) {
    if (!reloading && remembered() !== next) try { localStorage.setItem(KEY, next); } catch {}
    return;
  }
  if (reloading) return;
  try { localStorage.setItem(KEY, next); } catch { return; }
  reloading = true; // the answer to the save, its live event and a resync all bring the new language: one reload
  const reload = () => { window.dispatchEvent(new Event('orbit:language-reload')); location.reload(); };
  const wait = glideLeft();
  if (wait > 0) setTimeout(reload, wait); else reload();
}

/** How long the glide of a segment indicator (the Sprache pill) still runs, at most 400 ms: the reload waits for it,
 *  so the pill first slides to the new language. Nothing runs with reduced motion, and the page reloads at once. */
function glideLeft() {
  let left = 0;
  for (const animation of document.getAnimations?.() || []) {
    if (animation.playState !== 'running' || !animation.effect?.target?.matches?.('.segment__indicator')) continue;
    const { endTime, localTime } = animation.effect.getComputedTiming();
    if (Number.isFinite(endTime) && localTime != null) left = Math.max(left, endTime - localTime);
  }
  return Math.min(left, 400);
}

/**
 * The server writes fixed German lines into chats, previews, errors and the live status line (auth.rs, runner.rs,
 * group.rs, status.rs). In English they are shown in English. Every pattern is anchored to the whole line, so an
 * Orbi's own words, and any server text that is not listed here, stay as they are.
 */
const APPROVAL_LINES = {
  'Gibt Geld aus': 'Spends money', 'Veröffentlicht öffentlich im Netz': 'Publishes publicly on the web', 'Schickt Daten nach außen an': 'Sends data out to',
  'Sendet in deinem Namen': 'Sends in your name', 'Löscht endgültig': 'Deletes permanently', 'Liest Zugangsdaten': 'Reads login details',
  'Greift ins System ein': 'Changes the system', 'Ändert etwas dauerhaft': 'Changes something permanently', 'Liest deinen Kalender': 'Reads your calendar',
  'Lädt Teilnehmer ein': 'Invites attendees', 'Liest private Daten': 'Reads private data', 'Löscht endgültig (kein Papierkorb)': 'Deletes permanently (no Trash)',
  // crates/approvals: escape.rs, ways out of the sandbox of the Mac
  'Steuert andere Programme auf deinem Mac': 'Controls other apps on your Mac',
  'Startet ein Programm oder Skript auf deinem Mac': 'Starts an app or a script on your Mac',
  'Lässt auf deinem Mac später von selbst etwas laufen': 'Makes something run by itself on your Mac later',
  'Ändert, was beim Öffnen des Terminals oder beim Anmelden läuft': 'Changes what runs when Terminal opens or when you log in',
  'Gibt Befehle in ein offenes Terminal ein': 'Types commands into an open terminal',
  'Bedient ein Programm, das andere Programme starten kann': 'Uses an app that can start other apps',
  'Öffnet etwas auf deinem Mac': 'Opens something on your Mac',
  'Tippt in ein Programm, das OrbitBot nicht kennt': 'Types into an app OrbitBot does not know',
  // mac.rs, macrun.rs, ui_step.rs: commands and clicks on the Mac
  'Löscht am Papierkorb vorbei': 'Deletes without the Trash', 'Überschreibt und löscht endgültig': 'Overwrites and deletes permanently',
  'Löscht ein Laufwerk': 'Erases a drive', 'Skript löscht endgültig': 'Script deletes permanently',
  'Skript löscht endgültig (Python)': 'Script deletes permanently (Python)', 'Skript löscht endgültig (Node)': 'Script deletes permanently (Node)',
  'Überschreibt eine vorhandene Datei': 'Overwrites an existing file', 'Überschreibt womöglich eine vorhandene Datei': 'May overwrite an existing file',
  'Leert den Papierkorb': 'Empties the Trash', 'Löscht Einträge im Schlüsselbund': 'Deletes entries in the keychain', 'Ändert den Schlüsselbund': 'Changes the keychain',
  'Löscht ein Benutzerkonto': 'Deletes a user account', 'Löscht einen Eintrag im Benutzerverzeichnis': 'Deletes an entry in the user directory',
  'Ändert Sicherheits- oder Kontoeinstellungen': 'Changes security or account settings', 'Ändert Konto- oder Sicherheitseinstellungen': 'Changes account or security settings',
  'Ändert Sicherheitseinstellungen': 'Changes security settings', 'Ändert ein Passwort': 'Changes a password',
  'Öffnet Datenschutz, Sicherheit oder Passwörter in den Systemeinstellungen': 'Opens privacy, security or passwords in System Settings',
  'Kauft oder bezahlt': 'Buys or pays', 'Sendet oder postet in deinem Namen': 'Sends or posts in your name',
  'Bedient im Browser etwas, das OrbitBot nicht lesen kann': 'Uses something in the browser that OrbitBot cannot read',
  'Kann Geld kosten': 'May cost money', 'Sendet etwas in deinem Namen': 'Sends something in your name', 'Teilt oder veröffentlicht etwas': 'Shares or publishes something',
  // bash.rs, browser.rs, connector.rs
  'Zu lang oder zu verschachtelt, um sicher zu sein': 'Too long or too nested to be sure', 'Will im Browser einen Kauf-Knopf drücken': 'Wants to press a buy button in the browser',
  'Veröffentlicht etwas öffentlich im Netz': 'Publishes something publicly on the web', 'Sendet eine Nachricht in deinem Namen': 'Sends a message in your name',
  'Löscht etwas endgültig': 'Deletes something permanently', 'Nutzt Zugangsdaten': 'Uses login details', 'Ändert etwas am System': 'Changes something in the system',
  // app_bridge.rs: what an Orbi wants to change in the app
  'Einstellungen der App ändern': 'Change the app settings', 'Anweisungen für alle Orbis ändern': 'Change the instructions for all Orbis',
  'Einrichtung neu starten': 'Start the setup again', 'Programme installieren': 'Install programs', 'Spracheingabe installieren': 'Install voice input', 'Spracheingabe entfernen': 'Remove voice input',
  'Orbi löschen': 'Delete an Orbi', 'Chat leeren': 'Clear the chat', 'Datei löschen': 'Delete a file',
  'Computer eines Orbis zurücksetzen': 'Reset the computer of an Orbi', 'Computer eines Orbis löschen': 'Delete the computer of an Orbi',
  'Routine löschen': 'Delete a routine', 'Check-ins ändern': 'Change the check-ins', 'Skill löschen': 'Delete a skill', 'Bestehenden Skill überschreiben': 'Overwrite an existing skill',
  'Plugin-Konto trennen': 'Disconnect a plugin account', 'Plugin-Konten trennen': 'Disconnect plugin accounts',
  'MCP-Server hinzufügen': 'Add an MCP server', 'MCP-Server entfernen': 'Remove an MCP server', 'Gruppe löschen': 'Delete a group',
  'Gruppenchat leeren': 'Clear the group chat', 'Warenkorb leeren': 'Empty the cart',
  'Gemeinsames Gedächtnis ändern': 'Change the shared memory', 'Postfach mit Routine verbinden': 'Connect a mailbox to a routine',
};
const SHORTCUTS = { 'kann Geld ausgeben': 'can spend money', 'veröffentlicht': 'publishes', 'sendet in deinem Namen': 'sends in your name', 'löscht': 'deletes' };
const longestFirst = names => Object.keys(names).sort((a, b) => b.length - a.length).map(name => name.replace(/[()]/g, '\\$&')).join('|');
/** What a card says first, then the command or target, whom it goes to, or (a bounded way out of the sandbox) what else it does. */
const APPROVAL_LINE = new RegExp(`^(?:(${longestFirst(APPROVAL_LINES)})|Steuert (.+?) auf deinem Mac)(?:(: | an |\\. )([\\s\\S]*))?$`);
const UNPROTECTED = 'Das läuft ohne den Schutz von OrbitBot und kann an alle deine Daten: ';
/** The Mac apps a card names (`APPS` in escape.rs); every other one is called the same in English. */
const MAC_APPS = { Kalender: 'Calendar', Erinnerungen: 'Reminders', Notizen: 'Notes', Kontakte: 'Contacts', Musik: 'Music', Nachrichten: 'Messages', Fotos: 'Photos', Karten: 'Maps', Vorschau: 'Preview', Notizzettel: 'Stickies' };
function approvalLine(value) {
  const [, label, apps, joint, rest] = APPROVAL_LINE.exec(value) || [];
  if (!label && !apps) return null;
  const english = label ? APPROVAL_LINES[label] : `Controls ${apps.split(' und ').map(app => MAC_APPS[app] || app).join(' and ')} on your Mac`;
  if (joint === undefined) return english;
  if (joint === ' an ') return `${english} to ${rest}`;
  if (joint === ': ') return `${english}: ${rest}`;
  const more = rest.startsWith(UNPROTECTED) ? `This runs without OrbitBot’s protection and can reach all your data: ${rest.slice(UNPROTECTED.length)}` : approvalLine(rest);
  return more === null ? null : `${english}. ${more}`; // anything else behind the full stop is an Orbi's own sentence
}
const STORE_NAMES = { Kontakte: 'contacts', Nachrichten: 'messages', Mails: 'mail', Kalender: 'calendar', Erinnerungen: 'reminders', Notizen: 'notes', Fotos: 'photos', Browserverlauf: 'browser history', 'Passwörter': 'passwords' };
const EXACT = {
  // runner.rs, group.rs
  'Gestoppt.': 'Stopped.',
  'Okay, ich hab gestoppt.': 'Okay, I stopped.',
  // teach.rs, learn_api.rs, onepassword.rs (step 7 learning cards)
  'Zeig mir die Aufgabe einmal. Tipp auf „Fertig“, wenn du durch bist.': 'Show me the task once. Tap “Done” when you are through.',
  'Fähigkeit gelernt': 'Skill learned',
  'Gedächtnis': 'Memory',
  'Programm 1Password fehlt auf dem Server': 'The 1Password program is missing on the server',
  'Noch kein Service-Konto gespeichert.': 'No service account saved yet.',
  '1Password ist verbunden.': '1Password is connected.',
  'Pausiert. Die Aufgabennotiz bleibt erhalten.': 'Paused. The task note is kept.',
  "Ich warte, bis du fertig bist. 👍": "I'll wait until you're done. 👍",
  "Ich hab pausiert. Schick mir den Auftrag einfach nochmal, wenn's weitergehen soll.": "I paused. Just send me the task again when you want me to continue.",
  "Ich hab kurz pausiert und mache gleich weiter. 👍": "I paused for a moment and will continue right away. 👍",
  'Nach dem Neustart arbeite ich ab der gespeicherten Aufgabennotiz weiter.': 'After the restart I continue from the saved task note.',
  'Ein Neustart des Servers hat mich unterbrochen, bevor ich fertig war. Schick es nochmal, wenn du es noch brauchst.': 'A server restart interrupted me before I was done. Send it again if you still need it.',
  'Ich kann gerade nicht antworten. Den Grund findest du in meinem Einzelchat.': 'I cannot answer right now. You can find the reason in my own chat.',
  'Mein Nutzungslimit ist erreicht.': 'My usage limit is reached.',
  'Das Nutzungslimit ist erreicht.': 'The usage limit is reached.',
  'Ein Neustart des Servers hat mich kurz unterbrochen. Ich mache gleich selbst weiter.': 'A server restart interrupted me for a moment. I will go on by myself.',
  'Ein Neustart des Servers hat mich hier unterbrochen.': 'A server restart interrupted me here.',
  'OrbitBot ist kurz neu gestartet und hat mich hier unterbrochen.': 'OrbitBot restarted for a moment and interrupted me here.',
  'OrbitBot ist neu gestartet, bevor ich fertig war. Schick es nochmal, wenn du es noch brauchst.': 'OrbitBot restarted before I was done. Send it again if you still need it.',
  'OrbitBot ist kurz neu gestartet und hat mich unterbrochen. Ich mache gleich selbst weiter.': 'OrbitBot restarted for a moment and interrupted me. I will go on by myself.',
  'Nach dem Neustart mache ich da weiter, wo ich aufgehört hab.': 'After the restart I pick up where I left off.',
  'Auf deinem Mac läuft gerade etwas Größeres für mich. Das dauert ein bisschen.': 'Something bigger is running on your Mac for me right now. It will take a little while.',
  'Ich arbeite gerade an etwas auf deinem Mac, das dauert ein paar Minuten. Du musst nichts tun.': "I'm working on something on your Mac, it takes a few minutes. You don't need to do anything.",
  'Limit erreicht, geht später weiter.': 'Usage limit reached, continues later.',
  'Keine Antwort innerhalb der Frist.': 'No answer within the deadline.',
  'Darauf hat niemand rechtzeitig geantwortet.': 'Nobody answered in time.',
  // auth.rs, vault.rs
  'Die Anmeldung wurde nicht abgeschlossen.': 'The sign-in was not completed.',
  'Die Anmeldung hat keine Zugangsdaten hinterlassen.': 'The sign-in left no credentials.',
  'Der Code wurde nicht angenommen. Starte die Anmeldung noch einmal und nimm den neuen Code.': 'The code was not accepted. Start the sign-in again and use the new code.',
  'Die Anmeldung wurde abgebrochen.': 'The sign-in was cancelled.',
  'Das gehört zu einem Claude-Konto und ist kein API-Schlüssel. Wähl „Konto“, um dich damit anzumelden.': 'This belongs to a Claude account and is not an API key. Choose “Account” to sign in with it.',
  'Diese Anmeldung gibt es nicht mehr.': 'This sign-in no longer exists.',
  'Diese Anmeldung läuft nicht mehr.': 'This sign-in is no longer running.',
  'Der Code ist ungültig.': 'The code is not valid.',
  'Warte, bis Diktieren fertig installiert ist.': 'Wait until Dictation has finished installing.',
  'Diktieren wird gerade verwendet oder konnte nicht entfernt werden.': 'Dictation is in use right now or could not be removed.',
  'Die Installation hat nicht geklappt. Versuche es noch einmal.': 'The installation did not work. Please try again.',
  'Dieses Geheimnis benutzt nur OrbitBot selbst. Nutze das Plugin statt des Schlüssels.': 'Only OrbitBot itself uses this secret. Use the plugin instead of the key.',
  'Dieser Name ist für Programm-Schlüssel reserviert und nicht für Befehle oder Geheimnisse gedacht': 'This name is reserved for program keys and is not meant for commands or secrets.',
  'Dieses Programm nimmt keinen Schlüssel an.': 'This program does not accept a key.',
  'Das sieht nicht wie ein Schlüssel aus. Kopiere ihn noch einmal komplett.': 'That does not look like a key. Copy it again in full.',
  // share/deploy/install-server.sh: the setup progress of a new server
  'Einrichtung startet': 'Setup is starting',
  'Systempakete installieren': 'Installing system packages',
  'Docker einrichten': 'Setting up Docker',
  'Programme und Linux-Desktop für die Orbis laden': 'Downloading the programs and Linux desktop for the Orbis',
  'Spracheingabe einrichten': 'Setting up voice input',
  'Der Server hat gerade kein Internet. Sobald es da ist, geht es weiter': 'The server has no internet right now. It goes on as soon as it is back',
  'Das hat nicht geklappt. OrbitBot versucht es gleich noch einmal': 'That did not work. OrbitBot will try again in a moment',
  'Ein Download ist mehrmals abgebrochen. Prüfe die Internetverbindung des Servers und versuche es noch einmal.': 'A download broke off several times. Check the server’s internet connection and try again.',
  'Die Einrichtung ist mehrmals an derselben Stelle gescheitert. Versuche es später noch einmal. Einzelheiten stehen auf dem Server in /var/log/orbitbot-setup.log.': 'The setup failed several times at the same point. Try again later. The details are on the server in /var/log/orbitbot-setup.log.',
  'Die Einrichtung wurde auf dem Server abgebrochen. Versuche es noch einmal.': 'The setup was cut off on the server. Please try again.',
  'Der Speicher des Servers ist voll.': 'The server’s disk is full.',
  'Die Spracheingabe konnte nicht installiert werden. Du kannst sie in den Einstellungen erneut installieren.': 'Voice input could not be installed. You can install it again in Settings.',
  // status.rs: the live "what is the Orbi doing" sentences
  'Denkt nach': 'Thinking',
  'Schreibt die Antwort': 'Writing the answer',
  'Notiert den Stand der Aufgabe': 'Noting the state of the task',
  'Arbeitet an deiner Anfrage': 'Working on your request',
  'Wartet, bis ein anderer Orbi fertig ist': 'Waiting for another Orbi to finish',
  'Wartet, bis der Computer eingerichtet ist': 'Waiting until the computer is set up',
  'Schaut sich ein Bildschirmfoto an': 'Looks at a screenshot',
  'Öffnet eine Datei': 'Opens a file',
  'Plant die nächsten Schritte': 'Planning the next steps',
  'Bittet einen Helfer um Hilfe': 'Asking a helper for help',
  'Bedient den Browser': 'Using the browser',
  'Schaut auf den Bildschirm': 'Looking at the screen',
  'Durchsucht Dateien': 'Searching files',
  'Sucht nach Dateien': 'Looking for files',
  'Schaut in einen Ordner': 'Looking in a folder',
  'Sucht im Internet': 'Searching the web',
  'Öffnet eine Webseite': 'Opening a web page',
  'Räumt Dateien auf': 'Tidying up files',
  'Holt eine Datei von deinem Mac': 'Getting a file from your Mac',
  'Legt eine Datei auf deinen Mac': 'Putting a file on your Mac',
  'Schreibt in deine Notizen': 'Writing in your notes',
  'Liest in deinen Notizen': 'Reading your notes',
  'Sucht in deinen Notizen': 'Searching your notes',
  'Führt ein kleines Programm aus': 'Running a small program',
  'Baut und prüft das Projekt': 'Building and checking the project',
  'Schaut sich Änderungen an': 'Looking at changes',
  'Bearbeitet Dateien': 'Editing files',
  'Schaut sich Dateien an': 'Looking at files',
  'Verwaltet Dateien': 'Managing files',
  'Ruft Daten aus dem Internet ab': 'Fetching data from the web',
  'Richtet ein Hilfsprogramm ein': 'Setting up a helper program',
  'Sichert den Arbeitsstand': 'Saving the work in progress',
  'Wartet kurz': 'Waiting a moment',
  'Wertet Daten aus': 'Analysing data',
  'Wandelt eine Datei um': 'Converting a file',
  'Schaut nach den anderen Orbis': 'Checking on the other Orbis',
  'Fragt einen anderen Orbi': 'Asking another Orbi',
  'Schreibt dir eine Nachricht': 'Writing you a message',
  'Schreibt einen Entwurf': 'Writing a draft',
  'Stellt dir eine Frage': 'Asking you a question',
  'Bittet dich um Hilfe': 'Asking you for help',
  'Fragt nach deiner Erlaubnis': 'Asking for your permission',
  'Richtet einen Orbi ein': 'Setting up an Orbi',
  'Liest eine Anleitung': 'Reading a guide',
  'Blättert im bisherigen Chat': 'Looking back through the chat',
  'Liest das Arbeitsprotokoll': 'Reading the work log',
  'Richtet eine Routine ein': 'Setting up a routine',
  'Nutzt einen gespeicherten Zugang': 'Using a saved login',
  'Verbindet eine App': 'Connecting an app',
  'Schaut, welche Apps es gibt': 'Checking which apps there are',
  'Schreibt eine E-Mail': 'Writing an email',
  'Liest deine E-Mails': 'Reading your emails',
  'Trägt einen Termin ein': 'Adding an appointment',
  'Schaut in deinen Kalender': 'Looking at your calendar',
  'Legt eine Datei im Online-Speicher ab': 'Putting a file in online storage',
  'Sucht in deinen Online-Dateien': 'Searching your online files',
  'Arbeitet an einer Tabelle': 'Working on a spreadsheet',
  'Arbeitet an einem Dokument': 'Working on a document',
  'Schreibt eine Nachricht': 'Writing a message',
  'Liest Nachrichten': 'Reading messages',
  'Arbeitet an deinen Aufgaben': 'Working on your tasks',
  'Steuert die Musik': 'Controlling the music',
  'Das Mail-Limit ist voll. Ich versuche es später wieder.': 'The mail limit is full. I will try again later.',
  'Postfach pausiert': 'Mailbox paused',
  // mail/mod.rs, mail/ingest.rs: the status lines of a mail routine; shop/cart.rs: the empty cart
  'Anderes Postfach': 'Other mailbox',
  'Ältere Mails übersprungen': 'Older mails skipped',
  'Postfach getrennt': 'Mailbox disconnected',
  'Verbinde dein Postfach in den Einstellungen neu, dann geht die Routine weiter.': 'Connect your mailbox again in Settings, then the routine continues.',
  'Neue Mail': 'New mail',
  'Mails übersprungen': 'Mails skipped',
  'Warenkorb': 'Cart',
  'Der Warenkorb ist leer.': 'The cart is empty.',
  'Es kamen sehr viele Mails. Ältere wurden vielleicht übersprungen.': 'A lot of mail came in. Older ones may have been skipped.',
  'Unklar, ob gesendet: Der Server wurde dabei neu gestartet. Schau erst in deinen Gesendet-Ordner.': 'Unclear whether it was sent: the server restarted while sending. Check your Sent folder first.',
  // shop/watch.rs, shop/pay_b.rs, shop/pay_own.rs, shop/grant.rs: the status lines of watches and payments
  'Beobachtung läuft': 'Watch running',
  'Treffer': 'Hit',
  'Bitte selbst bezahlen': 'Please pay yourself',
  'Bitte bei der Bank bestätigen': 'Please confirm with your bank',
  'Nicht bezahlt': 'Not paid',
  'Unklar, ob bezahlt': 'Unclear whether paid',
  'Die Bank oder der Shop will eine Bestätigung, oder die Seite war unklar. Bitte Bank oder Bestellmail prüfen. Es wird nichts noch einmal bestellt.': 'The bank or the shop wants a confirmation, or the page was unclear. Please check your bank or the order mail. Nothing is ordered again.',
  'Die Kasse blieb nach dem Klick stehen. Bitte Bank oder Bestellmail prüfen. Es wird nichts noch einmal bestellt.': 'The checkout stopped after the click. Please check your bank or the order mail. Nothing is ordered again.',
  'Die Karte ist eingetragen. Deine Bank will die Zahlung bestätigen lassen: mach das auf dem Live-Bildschirm und tippe danach auf Erledigt.': 'The card is filled in. Your bank wants to confirm the payment: do that on the live screen, then tap Done.',
  'Kaufen widerrufen': 'Buying revoked',
  'OrbitBot ist neu gestartet, dabei wurde die Arbeit unterbrochen.': 'OrbitBot restarted, which interrupted the work.',
  'Für die Zusammenfassung fehlt ein Modell. Melde Claude (Sonnet) oder Codex (Sol) an.': 'The summary needs a model. Sign in to Claude (Sonnet) or Codex (Sol).',
  'Es läuft schon eine Zusammenfassung. Warte, bis sie fertig ist.': 'A summary is already running. Wait until it is done.',
  'Die Zusammenfassung hat länger als 2 Minuten gedauert. Versuch es gleich noch einmal.': 'The summary took longer than 2 minutes. Please try again in a moment.',
  'Die Zusammenfassung wurde unterbrochen. Starte sie neu.': 'The summary was interrupted. Start it again.',
  'Dafür fehlt Google Chrome auf deinem Mac. Installiere Google Chrome und versuch es noch einmal.': 'Google Chrome is missing on your Mac. Install Google Chrome and try again.',
  'Der Browser wird gerade eingerichtet. Versuch es in einer Minute noch einmal.': 'The browser is being set up. Try again in a minute.',
  'Der Browser ist auf diesem Computer ausgeschaltet.': 'The browser is turned off on this computer.',
};
const FILE_VERBS = { 'Löscht': 'Deleting', 'Speichert': 'Saving', 'Bearbeitet': 'Editing', 'Öffnet': 'Opening' };
const dropped = n => (n === '1' ? '1 waiting message dropped' : `${n} waiting messages dropped`);
const SERVER_LINES = [
  [/^Ich bin gerade abgemeldet\. Melde mich unter Einstellungen → Programme kurz neu an\.$/, () => 'I am signed out right now. Sign me in again briefly under Settings → Programs.'],
  [/^(.+?) ist nicht mehr angemeldet\. Melde dich unter Einstellungen → Programme neu an\.$/, (_, name) => `${name} is signed out. Sign in again under Settings → Programs.`],
  [/^(.+?) ist auf dem Server nicht installiert\.$/, (_, name) => `${name} is not installed on the server.`],
  [/^Anmeldung konnte nicht starten: ([^\n]+)$/, (_, why) => `The sign-in could not start: ${why}`],
  [/^Installation konnte nicht starten: ([^\n]+)$/, (_, why) => `The installation could not start: ${why}`],
  [/^Das Programm „(.+)“ kenne ich nicht\. Wähl in den Einstellungen ein anderes\.$/, (_, name) => `I do not know the program “${name}”. Choose another one in Settings.`],
  [/^Die Anmeldung hat nicht geklappt \(([^\n]+)\)\. Versuch es gleich nochmal\.$/, (_, why) => `The sign-in did not work (${why}). Please try again in a moment.`],
  [/^Die Installation hat nicht geklappt \(([^\n]+)\)\. Versuch es gleich nochmal\.$/, (_, why) => `The installation did not work (${why}). Please try again in a moment.`],
  [/^(.+?) ist noch nicht installiert\.$/, (_, name) => `${name} is not installed yet.`],
  [/^Okay, ich hab gestoppt\. (1|[1-9]\d*) wartende(?: Nachricht| Nachrichten) verworfen\.?$/, (_, n) => `Okay, I stopped. ${dropped(n)}.`],
  [/^Das hat länger als (\d+) Minuten gedauert, deshalb hab ich aufgehört\. Sag Bescheid, wenn ich weitermachen soll\.$/, (_, minutes) => `That took longer than ${minutes} minutes, so I stopped. Tell me if I should go on.`],
  [/^Unbekannter Harness "(.+)"\.$/, (_, name) => `Unknown harness "${name}".`],
  [/^Der Computer ist nicht erreichbar: ([^\n]+)$/, (_, why) => `The computer is not reachable: ${why}`],
  [/^Gestoppt[.:] (1|[1-9]\d*) wartende(?: Nachricht| Nachrichten) verworfen\.?$/, (_, n) => `Stopped. ${dropped(n)}.`],
  [/^Ich habe das Limit von (\d+) Minuten für eine Aufgabe erreicht und aufgehört\.$/, (_, minutes) => `I reached the limit of ${minutes} minutes for a task and stopped.`],
  [/^Limit erreicht, geht (?:am (\d\d)\.(\d\d)\. )?um (\d\d:\d\d) weiter\.$/, (_, day, month, time) => `Usage limit reached, continues ${day ? `on ${day}/${month} ` : ''}at ${time}.`],
  [/^(Löscht|Speichert|Bearbeitet|Öffnet) (?:die Datei (.+)|(eine geschützte Datei)|eine Datei)$/, (_, verb, name, protectedFile) => `${FILE_VERBS[verb]} ${name ? `the file ${name}` : protectedFile ? 'a protected file' : 'a file'}`],
  [/^Meldet sich bei (\S+) mit deinem Login aus 1Password an\.$/, (_, site) => `Signs in at ${site} with your login from 1Password.`],
  [/^Die Routine liest jetzt (\S+)\.$/, (_, email) => `The routine now reads ${email}.`],
  [/^(\S+) hat die Karte abgelehnt\. Nimm eine andere Karte in der neuen Bezahlkarte\.$/, (_, domain) => `${domain} declined the card. Use another card in the new pay card.`],
  [/^Die Routine „(.+)“ darf nicht mehr selbst kaufen\.$/, (_, name) => `The routine “${name}” may no longer buy on its own.`],
  [/^(.+): bei (-?\d+,\d\d \S+) oder weniger$/, (_, name, price) => `${name}: at ${price} or less`], // shop/watch.rs: a watch's goal
  [/^Bezahl (?:bei (\S+) im Browser|(auf dem Live-Bildschirm))\. Prüf: Gesamt (.+) bei (\S+)\. Tipp danach auf Erledigt\.$/, (_, site, _screen, total, domain) => `Pay ${site ? `at ${site} in your browser` : 'on the live screen'}. Check: total ${total} at ${domain}. Then tap Done.`], // shop/pay_a.rs show_handoff
  [/^(.+): wenn wieder da$/, (_, name) => `${name}: when back in stock`],
  [/^(\d+) Mails aus der Zeit ohne Verbindung\.$/, (_, n) => `${n} mails from the time without a connection.`],
  [/^Mindestens (\d+) Mails aus der Zeit ohne Verbindung\.$/, (_, n) => `At least ${n} mails from the time without a connection.`],
  [/^(.+?): zu viele Mails auf einmal, einige warten nicht\.$/, (_, name) => `${name}: too many mails at once, some do not wait.`],
  [/^(\d+) (?:neue Einträge|neuer Eintrag)$/, (_, n) => `${n} new ${n === '1' ? 'entry' : 'entries'}`], // learn_api.rs: "1 neuer Eintrag", "3 neue Einträge"
  [/^Die Gruppe wurde gestoppt\.$/, () => 'The group was stopped.'],
  [/^(\S+) wurde gestoppt\.$/, (_, name) => `${name} was stopped.`],
  [/^(\S+) wurde pausiert, bevor die Aufgabe fertig war\.$/, (_, name) => `${name} was paused before the task was done.`],
  [/^(\S+) war zu lange dran und hat aufgehört\.$/, (_, name) => `${name} took too long and stopped.`],
  [/^(\S+) ist nicht weitergekommen: ([\s\S]+)$/, (_, name, why) => `${name} did not get any further: ${why}`],
  [/^Dein Login auf (\S+) eintragen\?$/, (_, host) => `Enter your login for ${host}?`],
  [/^Dein Login für (.+) auf (\S+) eintragen\?$/, (_, label, host) => `Enter your login for ${label} on ${host}?`],
  [/^Diese Website \((.+)\) ist für den Eintrag nicht gespeichert\. „Immer erlauben“ fügt sie dem Eintrag hinzu\.$/, (_, site) => `This website (${site}) is not saved for the entry. “Always allow” adds it to the entry.`],
  [/^Die Zusammenfassung ist fehlgeschlagen: ([\s\S]+)$/, (_, why) => `The summary failed: ${why}`],
  [/^Der Befehl lief länger als (\d+) Sekunden und wurde gestoppt\.$/, (_, secs) => `The command ran longer than ${secs} seconds and was stopped.`],
  [/^Der Befehl mit dem Geheimnis ist fehlgeschlagen: ([\s\S]+)$/, (_, why) => `The command with the secret failed: ${why}`],
  [/^Der Befehl mit „(.+)“ ist mit (.+) beendet\.$/, (_, name, status) => `The command with “${name}” ended with ${status}.`],
  [/^Für „(.+)“ ist nichts gespeichert\.$/, (_, name) => `Nothing is saved for “${name}”.`],
  [/^Für „(.+)“ ist kein Passwort gespeichert\.$/, (_, name) => `No password is saved for “${name}”.`],
  [/^Öffnet die Webseite (\S+)$/, (_, host) => `Opening the web page ${host}`],
  [/^Sucht im Internet nach „(.+)“$/, (_, query) => `Searching the web for “${query}”`],
  // What an approval card says it does (crates/approvals), the command or target after it.
  [/^Kurzbefehl „(.+)“ (kann Geld ausgeben|veröffentlicht|sendet in deinem Namen|löscht)$/, (_, name, does) => `Shortcut “${name}” ${SHORTCUTS[does]}`], // mac.rs
  [/^Legt Orbi „(.+)“ an$/, (_, name) => `Creates the Orbi “${name}”`],
  [/^Lädt ein zu Termin „(.+)“ in „(.+)“$/, (_, title, calendar) => `Invites people to “${title}” in “${calendar}”`],
  [/^Sendet über (\S+): ([\s\S]*)$/, (_, channel, body) => `Sends by ${channel}: ${body}`],
  [/^Liest private Daten \(([^)]*)\)(?:: ([\s\S]*))?$/, (_, stores, rest) => `Reads private data (${stores.split(', ').map(store => STORE_NAMES[store] || store).join(', ')})${rest === undefined ? '' : `: ${rest}`}`],
];
export function serverText(text) {
  if (lang !== 'en' || !text) return text;
  const line = String(text).trim();
  const one = value => {
    if (Object.hasOwn(EXACT, value)) return EXACT[value];
    for (const [pattern, english] of SERVER_LINES) {
      const match = pattern.exec(value);
      if (match) return english(...match);
    }
    return approvalLine(value);
  };
  const whole = one(line);
  if (whole !== null) return whole;
  // Several errors of one run are joined by a blank line: translate the parts that are server lines.
  const parts = line.split(/\n\n/);
  if (parts.length < 2) return text;
  const done = parts.map(part => one(part.trim()));
  return done.some(part => part !== null) ? parts.map((part, index) => done[index] ?? part).join('\n\n') : text;
}

/**
 * Static markup in index.html carries its English text in attributes: `data-en` for the text,
 * `data-en-title`, `data-en-label` (aria-label) and `data-en-placeholder`.
 */
function translateMarkup(root = document) {
  if (lang !== 'en') return;
  root.querySelectorAll('[data-en]').forEach(element => { element.textContent = element.dataset.en; });
  root.querySelectorAll('[data-en-title]').forEach(element => { element.title = element.dataset.enTitle; });
  root.querySelectorAll('[data-en-label]').forEach(element => { element.setAttribute('aria-label', element.dataset.enLabel); });
  root.querySelectorAll('[data-en-placeholder]').forEach(element => { element.placeholder = element.dataset.enPlaceholder; });
}
if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', () => translateMarkup());
else translateMarkup();
