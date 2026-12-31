// The server understands de/en. Following the system is local to this browser.
// Resolve it before the first render, even when the last server language differs.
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

// Only words that tell the two apart: "in", "an" and "am" are both German and English, and so is the
// typed "is" ("ne jetz is es zu nett").
const WORDS = {
  de: new Set('ich du der die das den ist sind nicht und oder ein eine einen für mit mir mich mein meine dein bitte wie was wo wann zeig such suche buch buche reservier heute morgen abend uhr tisch mal auf im am ob kannst gib mach es zu ne nich nochmal jetz jetzt noch doch aber auch schon von bis'.split(' ')),
  en: new Set('i you the a are not and or for with me my your please how what where when show find search book reserve today tonight tomorrow table can could to of on at give make some any'.split(' ')),
};
/** The language of a message the user wrote, or null when it does not tell ("ok", "2"). */
export function detectLanguage(text) {
  const words = String(text || '').toLowerCase().match(/\p{L}+/gu) || [];
  const score = id => words.filter(word => WORDS[id].has(word)).length;
  const de = score('de') + (/[äöüß]/i.test(text || '') ? 2 : 0), en = score('en');
  return de === en ? null : de > en ? 'de' : 'en';
}

/** Which language each message of a chat speaks: that of the request it answers (`requestId`), else what the user wrote last. */
export function chatVoice() {
  const asked = new Map(); let said = null;
  return message => {
    if (message.role === 'user') { said = detectLanguage(message.text) || said; asked.set(message.id, said); }
    return asked.get(message.requestId) ?? said;
  };
}

/** The text in the UI language: t('Speichern', 'Save'). Both texts are written out in place. */
export const t = (de, en) => (lang === 'en' ? en : de);

let reloading = false;
/** True once a new language is stored and the page is about to reload in it (screens skip a repaint and a toast in the old one). */
export const languageReloading = () => reloading;

export const languageChoice = () => remembered() === 'system' ? 'system' : own;

let pendingChoice = false;
/** A settings event can arrive before the save returns. Only commit the local choice after success. */
export async function saveLanguage(choice, save) {
  pendingChoice = true;
  try {
    const saved = await save(pickLanguage(choice, navigator.language));
    applyChoice(choice);
    return saved;
  } finally { pendingChoice = false; }
}

function applyChoice(choice) {
  if (reloading) return;
  const next = pickLanguage(choice, navigator.language);
  if (remembered() !== choice) try { localStorage.setItem(KEY, choice); } catch { return; }
  if (next === own) return;
  reloading = true;
  window.dispatchEvent(new Event('orbit:language-reload'));
  location.reload();
}

export function useLanguage(value) {
  if (pendingChoice || languageChoice() === 'system') return;
  if (value === 'de' || value === 'en') applyChoice(value);
}

window.addEventListener('languagechange', () => {
  if (languageChoice() === 'system') applyChoice('system');
});

/**
 * The server writes fixed German lines into chats, previews, errors and the live status line (auth.rs, runner.rs,
 * group.rs, status.rs). In English they are shown in English. Every pattern is anchored to the whole line, so an
 * Orbi's own words, and any server text that is not listed here, stay as they are.
 */
/** ui_step.rs: what sends when no button is named ("Sendet oder postet in deinem Namen: Eingabe bestätigen (…)"). */
const SEND_STEPS = { 'Eingabe bestätigen': 'Confirm the input', 'Text mit Zeilenumbruch': 'Text with a line break', 'Tastenkürzel zum Senden': 'Keyboard shortcut for sending' };
const SEND_STEP = new RegExp(`^(?:${Object.keys(SEND_STEPS).join('|')})(?=$| \\()`);
/** deleted.rs: what a tool of a connected app deletes ("Löscht einen Termin endgültig: Google Calendar"). */
const DELETED = {
  'einen Termin': 'an event', 'mehrere Termine': 'several events', 'einen Kalender': 'a calendar', 'mehrere Kalender': 'several calendars', 'eine Aufgabe': 'a task',
  'mehrere Aufgaben': 'several tasks', 'eine Erinnerung': 'a reminder', 'mehrere Erinnerungen': 'several reminders', 'eine Mail': 'an email', 'mehrere Mails': 'several emails',
  'eine Nachricht': 'a message', 'mehrere Nachrichten': 'several messages', 'einen Verlauf': 'a conversation', 'mehrere Verläufe': 'several conversations', 'einen Entwurf': 'a draft',
  'mehrere Entwürfe': 'several drafts', 'eine Datei': 'a file', 'mehrere Dateien': 'several files', 'einen Ordner': 'a folder', 'mehrere Ordner': 'several folders', 'eine Seite': 'a page',
  'mehrere Seiten': 'several pages', 'einen Abschnitt': 'a section', 'mehrere Abschnitte': 'several sections', 'eine Notiz': 'a note', 'mehrere Notizen': 'several notes',
  'einen Kommentar': 'a comment', 'mehrere Kommentare': 'several comments', 'ein Label': 'a label', 'mehrere Labels': 'several labels', 'einen Beitrag': 'a post',
  'mehrere Beiträge': 'several posts', 'ein Video': 'a video', 'mehrere Videos': 'several videos', 'ein Bild': 'a picture', 'mehrere Bilder': 'several pictures',
  'eine Playlist': 'a playlist', 'mehrere Playlists': 'several playlists', 'einen Kontakt': 'a contact', 'mehrere Kontakte': 'several contacts', 'eine Liste': 'a list',
  'mehrere Listen': 'several lists', 'eine Karte': 'a card', 'mehrere Karten': 'several cards', 'ein Board': 'a board', 'mehrere Boards': 'several boards', 'ein Projekt': 'a project',
  'mehrere Projekte': 'several projects', 'ein Ticket': 'a ticket', 'mehrere Tickets': 'several tickets', 'einen Kanal': 'a channel', 'mehrere Kanäle': 'several channels',
  'ein Repository': 'a repository', 'mehrere Repositorys': 'several repositories', 'einen Branch': 'a branch', 'mehrere Branches': 'several branches', 'ein Release': 'a release',
  'mehrere Releases': 'several releases', 'ein Geheimnis': 'a secret', 'mehrere Geheimnisse': 'several secrets', 'einen Webhook': 'a webhook', 'mehrere Webhooks': 'several webhooks',
  'eine Zeile': 'a row', 'mehrere Zeilen': 'several rows', 'eine Spalte': 'a column', 'mehrere Spalten': 'several columns', 'eine Tabelle': 'a table', 'mehrere Tabellen': 'several tables',
  'ein Tabellenblatt': 'a sheet', 'mehrere Tabellenblätter': 'several sheets', 'eine Datenbank': 'a database', 'mehrere Datenbanken': 'several databases', 'einen Eintrag': 'an entry',
  'mehrere Einträge': 'several entries', 'eine Person': 'a person', 'mehrere Personen': 'several people',
};
const APPROVAL_LINES = {
  ...Object.fromEntries(Object.entries(DELETED).map(([german, english]) => [`Löscht ${german} endgültig`, `Deletes ${english} permanently`])),
  ...SEND_STEPS,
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
  'Führt ein Skript aus, das OrbitBot nicht lesen kann': 'Runs a script OrbitBot cannot read',
  'Die alte Fassung lässt sich nicht vorher sichern.': 'The old version cannot be saved first.',
  'Startet Befehle, die erst beim Ausführen feststehen': 'Starts commands that are only known when it runs',
  'Was es genau tut, zeigt sich erst beim Ausführen.': 'What exactly it does shows only when it runs.',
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
  'Löscht etwas endgültig': 'Deletes something permanently', 'Ziel steht erst beim Ausführen fest': 'Target is only known when it runs', 'Nutzt Zugangsdaten': 'Uses login details', 'Ändert etwas am System': 'Changes something in the system',
  'Schreibt in eine verbundene App': 'Writes to a connected app',
  // app_bridge.rs: what an Orbi wants to change in the app
  'Einstellungen der App ändern': 'Change the app settings', 'Anweisungen für alle Orbis ändern': 'Change the instructions for all Orbis',
  'Einrichtung neu starten': 'Start the setup again', 'Programme installieren': 'Install programs', 'Spracheingabe installieren': 'Install voice input', 'Spracheingabe entfernen': 'Remove voice input',
  'Orbi löschen': 'Delete an Orbi', 'Chat leeren': 'Clear the chat', 'Datei löschen': 'Delete a file',
  'Computer eines Orbis zurücksetzen': 'Reset the computer of an Orbi', 'Computer eines Orbis löschen': 'Delete the computer of an Orbi',
  'Routine löschen': 'Delete a routine', 'Proaktiv ändern': 'Change “Proactive”', 'Check-ins ändern': 'Change the check-ins', 'Skill löschen': 'Delete a skill', 'Bestehenden Skill überschreiben': 'Overwrite an existing skill',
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
/** What crates/approvals (connector.rs) puts in place of a value it does not show. */
const VALUE_MARKS = { '[Inhalt enthält möglicherweise Zugangsdaten und wird nicht angezeigt]': '[may contain login details and is not shown]', '[weitere Angaben nicht angezeigt]': '[more values not shown]', '… [gekürzt]': '… [shortened]',
  'Ziel steht erst beim Ausführen fest': 'target is only known when it runs', 'bisherigen Stand auf dem Git-Server': 'the previous state on the Git server', '(Zweig ': '(branch ' };
export const valueMarks = text => (lang === 'en' ? Object.entries(VALUE_MARKS).reduce((line, [german, english]) => line.replaceAll(german, english), text) : text);
function approvalLine(value) {
  const [, label, apps, joint, rest] = APPROVAL_LINE.exec(value) || [];
  if (!label && !apps) return null;
  const english = label ? APPROVAL_LINES[label] : `Controls ${apps.split(' und ').map(app => MAC_APPS[app] || app).join(' and ')} on your Mac`;
  if (joint === undefined) return english;
  if (joint === ' an ') return `${english} to ${valueMarks(rest)}`;
  if (joint === ': ') return `${english}: ${label === 'Sendet oder postet in deinem Namen' ? rest.replace(SEND_STEP, step => SEND_STEPS[step]) : valueMarks(rest)}`;
  const more = rest.startsWith(UNPROTECTED) ? `This runs without OrbitBot’s protection and can reach all your data: ${rest.slice(UNPROTECTED.length)}` : approvalLine(rest);
  return more === null ? null : `${english}. ${more}`; // anything else behind the full stop is an Orbi's own sentence
}
const STORE_NAMES = { Kontakte: 'contacts', Nachrichten: 'messages', Mails: 'mail', Kalender: 'calendar', Erinnerungen: 'reminders', Notizen: 'notes', Fotos: 'photos', Browserverlauf: 'browser history', 'Passwörter': 'passwords',
  'SSH-Schlüssel': 'SSH keys', '.env-Datei': '.env file', 'geheime Schlüssel': 'secret keys', 'gespeicherte Anmeldungen': 'saved logins' };
const storeNames = stores => stores.split(', ').map(store => STORE_NAMES[store] || store).join(', ');
const EXACT = {
  // runner.rs, group.rs
  'Gestoppt.': 'Stopped.',
  'Okay, ich hab gestoppt.': 'Okay, I stopped.',
  // connector.rs: below hidden values on an approval card
  'Zugangsdaten werden nicht angezeigt. Prüfe, welchem Dienst du den Zugriff erlaubst.': 'Login details are not shown. Check which service you give access to.',
  // teach.rs, learn_api.rs, onepassword.rs (step 7 learning cards)
  'Zeig mir die Aufgabe einmal. Tipp auf „Fertig“, wenn du durch bist.': 'Show me the task once. Tap “Done” when you are through.',
  'Fähigkeit gelernt': 'Skill learned',
  'Gedächtnis': 'Memory',
  'Programm 1Password fehlt auf dem Server': 'The 1Password program is missing on the server',
  'Noch kein Service-Konto gespeichert.': 'No service account saved yet.',
  'Schlüssel des 1Password-Service-Kontos': 'Key of the 1Password service account',
  '1Password ist verbunden.': '1Password is connected.',
  '1Password antwortet nicht.': '1Password does not answer.',
  '1Password hat den Aufruf abgelehnt.': '1Password refused the request.',
  '1Password hat eine unlesbare Liste geschickt.': '1Password sent a list that cannot be read.',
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
  'OrbitBot ist neu gestartet, bevor ich fertig war. Ein Teil kann schon erledigt sein. Schick es nochmal, wenn du es noch brauchst.': 'OrbitBot restarted before I was done. Part of it may already be done. Send it again if you still need it.',
  'OrbitBot ist neu gestartet. Die offene Karte gilt weiter.': 'OrbitBot restarted. The open card still counts.',
  'OrbitBot ist kurz neu gestartet und hat mich unterbrochen. Ich mache gleich selbst weiter.': 'OrbitBot restarted for a moment and interrupted me. I will go on by myself.',
  'Nach dem Neustart mache ich da weiter, wo ich aufgehört hab.': 'After the restart I pick up where I left off.',
  'Auf deinem Mac läuft gerade etwas Größeres für mich. Das dauert ein bisschen.': 'Something bigger is running on your Mac for me right now. It will take a little while.',
  'Ich arbeite gerade an etwas auf deinem Mac, das dauert ein paar Minuten. Du musst nichts tun.': "I'm working on something on your Mac, it takes a few minutes. You don't need to do anything.",
  'Limit erreicht, geht später weiter.': 'Usage limit reached, continues later.',
  'Keine Antwort innerhalb der Frist.': 'No answer within the deadline.',
  'Darauf hat niemand rechtzeitig geantwortet.': 'Nobody answered in time.',
  // auth.rs, vault.rs
  'Die Anmeldung wurde nicht abgeschlossen.': 'The sign-in was not completed.',
  'Die Anmeldung ist abgelaufen. Starte sie noch einmal.': 'The sign-in has expired. Start it again.',
  'Die Anmeldung wurde an anderer Stelle neu gestartet.': 'The sign-in was started again somewhere else.',
  'Die Anmeldung hat keine Zugangsdaten hinterlassen.': 'The sign-in left no credentials.',
  'Der Code wurde nicht angenommen. Starte die Anmeldung noch einmal und nimm den neuen Code.': 'The code was not accepted. Start the sign-in again and use the new code.',
  'Die Anmeldung wurde abgebrochen.': 'The sign-in was cancelled.',
  'Das gehört zu einem Claude-Konto und ist kein API-Schlüssel. Wähl „Konto“, um dich damit anzumelden.': 'This belongs to a Claude account and is not an API key. Choose “Account” to sign in with it.',
  'Diese Anmeldung gibt es nicht mehr.': 'This sign-in no longer exists.',
  'Diese Anmeldung läuft nicht mehr.': 'This sign-in is no longer running.',
  'Der Code ist ungültig.': 'The code is not valid.',
  'Diese Anmeldung nimmt keine Eingabe an.': 'This sign-in does not accept any input.',
  'Warte, bis Diktieren fertig installiert ist.': 'Wait until Dictation has finished installing.',
  'Diktieren wird gerade verwendet oder konnte nicht entfernt werden.': 'Dictation is in use right now or could not be removed.',
  'Die Installation hat nicht geklappt. Versuche es noch einmal.': 'The installation did not work. Try again.',
  'Die Einrichtung des Servers läuft noch und lädt das gerade. Versuche es danach noch einmal.': 'The setup of the server is still running and loads this right now. Try again when it is through.',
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
  'Die Einrichtung wurde auf dem Server abgebrochen. Versuche es noch einmal.': 'The setup was cut off on the server. Try again.',
  'Der Speicher des Servers ist voll.': 'The server’s disk is full.',
  'Die Notizen über dich (USER.md) lassen sich nicht lesen. Es wurde nichts geändert.': 'The notes about you (USER.md) cannot be read. Nothing was changed.',
  'Eine Datei aus einer Gruppe ließ sich nicht an den nächsten Orbi übergeben. Versuch das Löschen noch einmal.': 'A file of a group could not be handed to the next Orbi. Try deleting again.',
  'Die Spracheingabe konnte nicht installiert werden. Du kannst sie in den Einstellungen erneut installieren.': 'Voice input could not be installed. You can install it again in Settings.',
  // status.rs: the live "what is the Orbi doing" sentences
  // First person (now); the third-person ones below stay for steps saved by older versions.
  'Ich denke nach': 'Thinking',
  'Ich schreibe die Antwort': 'Writing the answer',
  'Ich notiere mir den Stand': 'Noting where I am',
  'Ich bin an deiner Sache dran': 'I’m on your request',
  'Ich schaue mir ein Bildschirmfoto an': 'I’m looking at a screenshot',
  'Ich plane die nächsten Schritte': 'I’m planning the next steps',
  'Ich hole mir einen Helfer dazu': 'I’m bringing in a helper',
  'Ich bin im Browser unterwegs': 'I’m working in the browser',
  'Ich schaue auf den Bildschirm': 'I’m looking at the screen',
  'Ich suche in Dateien': 'I’m searching files',
  'Ich suche die passenden Dateien': 'I’m looking for the right files',
  'Ich schaue in einen Ordner': 'I’m looking in a folder',
  'Ich suche im Internet': 'I’m searching the web',
  'Ich schaue mir eine Webseite an': 'I’m looking at a web page',
  'Ich bearbeite Dateien': 'I’m editing files',
  'Ich schaue mir Dateien an': 'I’m looking at files',
  'Ich räume Dateien auf': 'I’m tidying up files',
  'Ich sortiere Dateien': 'I’m sorting files',
  'Ich öffne eine Datei': 'I’m opening a file',
  'Ich hole Daten aus dem Internet': 'I’m fetching data from the web',
  'Ich richte mir ein Werkzeug ein': 'I’m setting up a tool',
  'Ich lasse ein kleines Programm laufen': 'I’m running a small program',
  'Ich baue und prüfe das Projekt': 'I’m building and checking the project',
  'Ich schaue mir Änderungen an': 'I’m looking at changes',
  'Ich sichere den Arbeitsstand': 'I’m saving the work so far',
  'Ich warte kurz': 'I’m waiting a moment',
  'Ich werte Daten aus': 'I’m going through the data',
  'Ich wandle eine Datei um': 'I’m converting a file',
  'Ich schaue nach den anderen Orbis': 'I’m checking on the other Orbis',
  'Ich frage einen anderen Orbi': 'I’m asking another Orbi',
  'Ich schreibe dir': 'I’m writing to you',
  'Ich schreibe einen Entwurf': 'I’m writing a draft',
  'Ich stelle dir eine Frage': 'I’m asking you a question',
  'Ich bitte dich um Hilfe': 'I’m asking you for help',
  'Ich frage dich um Erlaubnis': 'I’m asking for your permission',
  'Ich richte einen Orbi ein': 'I’m setting up an Orbi',
  'Ich lese eine Anleitung': 'I’m reading a guide',
  'Ich blättere in unserem Chat': 'I’m looking back through our chat',
  'Ich lese mein Arbeitsprotokoll': 'I’m reading my work log',
  'Ich richte eine Routine ein': 'I’m setting up a routine',
  'Ich nutze einen gespeicherten Zugang': 'I’m using a saved login',
  'Ich schreibe in deine Notizen': 'I’m writing in your notes',
  'Ich lese in deinen Notizen': 'I’m reading your notes',
  'Ich suche in deinen Notizen': 'I’m searching your notes',
  'Ich hole eine Datei von deinem Mac': 'I’m getting a file from your Mac',
  'Ich lege eine Datei auf deinen Mac': 'I’m putting a file on your Mac',
  'Ich arbeite auf deinem Mac': 'I’m working on your Mac',
  'Ich verbinde eine App': 'I’m connecting an app',
  'Ich schaue, welche Apps es gibt': 'I’m checking which apps there are',
  'Ich schreibe eine E-Mail': 'I’m writing an email',
  'Ich lese deine E-Mails': 'I’m reading your emails',
  'Ich trage einen Termin ein': 'I’m adding an appointment',
  'Ich schaue in deinen Kalender': 'I’m looking at your calendar',
  'Ich lege eine Datei im Online-Speicher ab': 'I’m putting a file in online storage',
  'Ich suche in deinen Online-Dateien': 'I’m searching your online files',
  'Ich arbeite an einer Tabelle': 'I’m working on a spreadsheet',
  'Ich arbeite an einem Dokument': 'I’m working on a document',
  'Ich schreibe eine Nachricht': 'I’m writing a message',
  'Ich lese Nachrichten': 'I’m reading messages',
  'Ich arbeite an deinen Aufgaben': 'I’m working on your tasks',
  'Ich steuere die Musik': 'I’m controlling the music',
  'Ich stelle dir Produkte zusammen': 'I’m putting products together for you',
  'Ich kümmere mich um deinen Einkauf': 'I’m taking care of your shopping',
  'Ich mache dir eine Karte': 'I’m making you a card',
  'Ich schaue nach dem Wetter': 'I’m checking the weather',
  'Ich suche passende Orte': 'I’m looking for places',
  'Ich lese deine Nachricht': 'I’m reading your message',
  'Ich kümmere mich um deine Routine': 'I’m taking care of your routine',
  'Ich lese den Auftrag eines anderen Orbis': 'I’m reading another Orbi’s task',
  'Ich mache mich an die Arbeit': 'I’m getting to work',
  'Ich lese in meinen Notizen': 'I’m reading my notes',
  'Ich schreibe in meine Notizen': 'I’m writing in my notes',
  'Denkt nach': 'Thinking',
  'Schreibt die Antwort': 'Writing the answer',
  'Notiert den Stand der Aufgabe': 'Noting the state of the task',
  'Arbeitet an deiner Anfrage': 'Working on your request', 'Arbeitet auf deinem Mac': 'Working on your Mac', 'Wartet auf dich': 'Waiting for you',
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
  'Ältere Mails übersprungen': 'Older emails skipped',
  'Postfach getrennt': 'Mailbox disconnected',
  'Verbinde dein Postfach in den Einstellungen neu, dann geht die Routine weiter.': 'Connect your mailbox again in Settings, then the routine continues.',
  'Neue Mail': 'New mail',
  'Mails übersprungen': 'Emails skipped',
  'Eigene Mail übersprungen': 'Skipped your own email',
  'Warenkorb': 'Cart',
  'Der Warenkorb ist leer.': 'The cart is empty.',
  'Es kamen sehr viele Mails. Ältere wurden vielleicht übersprungen.': 'A lot of mail came in. Older ones may have been skipped.',
  'Unklar, ob gesendet. Schau erst in deinen Gesendet-Ordner, bevor du es noch einmal sendest.': 'Unclear whether it was sent. Check your Sent folder before you send it again.',
  'Unklar, ob gesendet: Der Server wurde dabei neu gestartet. Schau erst in deinen Gesendet-Ordner.': 'Unclear whether it was sent: the server restarted while sending. Check your Sent folder first.',
  // shop/watch.rs, shop/pay_b.rs, shop/pay_own.rs, shop/grant.rs: the status lines of watches and payments
  'Beobachtung läuft': 'Watch running',
  'Treffer': 'Hit',
  'Seite gesperrt': 'Page blocked',
  'Seite nicht lesbar': 'Page not readable',
  'Seite nicht erreichbar': 'Page not reachable',
  'Bitte selbst bezahlen': 'Please pay yourself',
  'Bitte bei der Bank bestätigen': 'Please confirm with your bank',
  'Nicht bezahlt': 'Not paid',
  'Unklar, ob bezahlt': 'Unclear whether paid',
  'Der Orbi wartet noch': 'The Orbi is still waiting',
  'Aufnahme abgebrochen': 'Recording lost',
  'OrbitBot ist neu gestartet, die Aufnahme ist weg. Mach es bitte nochmal vor.': 'OrbitBot restarted and the recording is gone. Please show it once more.',
  'Die Kasse ist noch offen': 'The checkout is still open',
  'Stopp beendet nur die Arbeit, nicht das Bezahlen. Tippe auf der Karte im Chat auf Erledigt oder Gerade nicht, dann kann der Orbi weitermachen.': 'Stop ends only the work, not the payment. Tap Done or Not now on the card in the chat, then the Orbi can go on.',
  'Das Bezahlen läuft noch': 'The payment is still running',
  'Der Server hat schon auf Bezahlen geklickt, das lässt sich nicht mehr stoppen. Das Ergebnis steht gleich hier.': 'The server has already clicked Pay, that can no longer be stopped. The result shows here in a moment.',
  'Du hast vor dem Bezahlen gestoppt. Es ist nichts bestellt und nichts bezahlt.': 'You stopped before the payment. Nothing was ordered and nothing was paid.',
  'In der Kasse liegt inzwischen ein anderer Einkauf. Der Orbi stellt diesen neu zusammen, dann kommt eine neue Bezahlkarte.': 'The checkout holds another purchase by now. The Orbi puts this one together again, then a new pay card comes.',
  'In der Kasse steht vielleicht noch deine Karte. Tippe auf der Karte im Chat auf Erledigt oder Gerade nicht, dann macht er weiter.': 'Your card may still be in the checkout. Tap Done or Not now on the card in the chat, then the Orbi goes on.',
  'Die Bank oder der Shop will eine Bestätigung, oder die Seite war unklar. Bitte Bank oder Bestellmail prüfen. Es wird nichts noch einmal bestellt.': 'The bank or the shop wants a confirmation, or the page was unclear. Please check your bank or the order mail. Nothing is ordered again.',
  'Die Kasse blieb nach dem Klick stehen. Bitte Bank oder Bestellmail prüfen. Es wird nichts noch einmal bestellt.': 'The checkout stopped after the click. Please check your bank or the order mail. Nothing is ordered again.',
  'Die Karte ist eingetragen. Deine Bank will die Zahlung bestätigen lassen: mach das auf dem Live-Bildschirm und tippe danach auf Erledigt.': 'The card is filled in. Your bank wants to confirm the payment: do that on the live screen, then tap Done.',
  'Bitte Bank oder Bestellmail prüfen. Es wird nichts noch einmal bestellt.': 'Please check your bank or the order mail. Nothing is ordered again.',
  'Die Seite nach dem Bezahlen war unklar. Bitte Bank oder Bestellmail prüfen.': 'The page after the payment was unclear. Please check your bank or the order mail.',
  'Bitte selbst freigeben': 'Please approve it yourself',
  'Kaufen widerrufen': 'Buying revoked',
  'OrbitBot ist neu gestartet, dabei wurde die Arbeit unterbrochen.': 'OrbitBot restarted, which interrupted the work.',
  'Für die Zusammenfassung fehlt ein Modell. Melde Claude (Sonnet) oder Codex (Sol) an.': 'The summary needs a model. Sign in to Claude (Sonnet) or Codex (Sol).',
  'Es läuft schon eine Zusammenfassung. Warte, bis sie fertig ist.': 'A summary is already running. Wait until it is done.',
  'Die Zusammenfassung hat länger als 2 Minuten gedauert. Versuch es gleich noch einmal.': 'The summary took longer than 2 minutes. Try again in a moment.',
  'Die Zusammenfassung wurde unterbrochen. Starte sie neu.': 'The summary was interrupted. Start it again.',
  'Dafür fehlt Google Chrome auf deinem Mac. Installiere Google Chrome und versuch es noch einmal.': 'Google Chrome is missing on your Mac. Install Google Chrome and try again.',
  'Der Browser wird gerade eingerichtet. Versuch es in einer Minute noch einmal.': 'The browser is being set up. Try again in a minute.',
  'Der Browser ist auf diesem Computer ausgeschaltet.': 'The browser is turned off on this computer.',
};
/** Why the server does not pay by itself (shop/pay_own.rs, pay_b.rs, pay_c.rs): the first part of a status line. */
const PAY_REASONS = {
  'Der Browser steht nicht auf der Kasse des Shops.': 'The browser is not on the shop’s checkout.',
  'Die Bank will die Zahlung direkt bestätigen lassen.': 'The bank wants to confirm the payment directly.',
  'Die Kasse rechnet in einer anderen Währung als die Bestellung.': 'The checkout uses another currency than the order.',
  'Die Kasse zeigt eine Prüfung gegen Roboter.': 'The checkout shows a check against robots.',
  'Die Kartenfelder liegen in einem Rahmen eines unbekannten Anbieters.': 'The card fields are in a frame of an unknown provider.',
  'Die Kartenfelder der Kasse habe ich nicht sicher erkannt.': 'I could not recognise the card fields of the checkout for sure.',
  'Den Betrag der Kasse konnte ich nicht sicher lesen.': 'I could not read the amount at the checkout for sure.',
  'Den Betrag der Kasse konnte ich nicht lesen.': 'I could not read the amount at the checkout.',
  'Den Betrag der Kasse gibt es nicht.': 'The checkout shows no amount.',
  'Den Knopf zum Bezahlen habe ich nicht sicher erkannt.': 'I could not recognise the pay button for sure.',
  'Der Shop fragt nach der Prüfnummer.': 'The shop asks for the security code.',
  'Der Orbi ließ sich nicht anhalten.': 'The Orbi could not be paused.',
  'Auf der Kasse fehlt noch eine Angabe, zum Beispiel ein Häkchen.': 'Something is still missing at the checkout, for example a tick.',
  'Der Browser des Orbis antwortet nicht.': 'The Orbi’s browser does not answer.',
  'Ein Kartenfeld der Kasse ließ sich nicht ausfüllen.': 'A card field of the checkout could not be filled in.',
  'Die Kasse hat sich geändert.': 'The checkout has changed.',
  'Für diesen Shop kann der Server die Karte nicht eintragen.': 'The server cannot fill in the card for this shop.',
  'Die Kasse ist keine bekannte Bezahlseite.': 'The checkout is not a known payment page.',
  'Die Kasse ließ sich nicht öffnen.': 'The checkout could not be opened.',
  'Die Kasse ließ sich nicht lesen.': 'The checkout could not be read.',
  'Für diesen Shop gibt es keine Bezahl-Anleitung.': 'There are no payment instructions for this shop.',
  'Die gespeicherte Karte ist abgelaufen.': 'The saved card has expired.',
  'Die gespeicherte Karte hat keine Prüfnummer, und dieser Shop fragt danach.': 'The saved card has no security code, and this shop asks for it.',
  'Der Bezahl-Container startet nicht.': 'The payment container does not start.',
  'Die Erlaubnis gilt nicht mehr.': 'The permission is no longer valid.',
  'Die Karte gibt es nicht mehr.': 'The card no longer exists.',
  'Die Karte lässt sich nicht lesen.': 'The card cannot be read.',
  'In der Karte fehlt die Nummer.': 'The card has no number.',
};
const payReason = why => PAY_REASONS[why] || why.replace(/^Die Kasse verlangt (.+) statt (.+)\.$/, 'The checkout asks for $1 instead of $2.');
const FILE_VERBS = { 'Löscht': 'Deleting', 'Speichert': 'Saving', 'Bearbeitet': 'Editing', 'Öffnet': 'Opening' };
const OWN_VERBS = { 'lösche': 'deleting', 'speichere': 'saving', 'bearbeite': 'editing', 'öffne': 'opening' };
const dropped = n => (n === '1' ? '1 waiting message dropped' : `${n} waiting messages dropped`);
const WATCH_GOALS = [
  [/^Meldung unter (.+)$/, 'told below $1'],
  [/^Meldung bei (.+) \(Währung des Shops\) oder weniger$/, 'told at $1 (currency of the shop) or less'],
  [/^Meldung bei (.+) oder weniger$/, 'told at $1 or less'],
  [/^Grenze (.+) schon erreicht, Meldung erst, wenn es billiger wird$/, 'limit $1 already reached, told only when it gets cheaper'],
  [/^ist jetzt schon da$/, 'in stock already'],
  [/^Meldung, wenn wieder da$/, 'told when back in stock'],
];
const watchGoal = goal => {
  const hit = WATCH_GOALS.find(([pattern]) => pattern.test(goal));
  return hit ? goal.replace(hit[0], hit[1]) : goal;
};
// What a page load takes along (crates/approvals, sends.rs).
const SENT_ALONG = {
  'einen Text im Befehl': 'a text in the command', 'eine Anmeldung oder Kopfzeile mit einem gelesenen Wert': 'a sign-in or header with a value it read',
  'eine E-Mail-Adresse': 'an email address', 'eine Telefonnummer': 'a phone number', 'einen langen oder kodierten Wert': 'a long or encoded value',
  'einen ganzen Satz': 'a whole sentence', 'eine eigene Kopfzeile mit Text': 'a header of its own with text',
};
const SERVER_LINES = [
  [/^(.+) bei (\S+): (heute [^,]*,\d\d [^,]+|Preis heute unbekannt), (.+)$/, (_, article, shop, today, goal) => `${article} at ${shop}: ${today.startsWith('heute ') ? `today ${today.slice(6)}` : 'price today unknown'}, ${watchGoal(goal)}`],
  [/^(.+): Der Server kann auf der Seite nicht lesen, worauf die Beobachtung wartet \(Preis oder Vorrat\)\. So kommt kein Hinweis\.$/, (_, name) => `${name}: The server cannot read on the page what the watch waits for (price or stock). You will get no hint this way.`],
  [/^(.+): Zweimal kam keine Antwort\. Der Server versucht es alle 6 Stunden weiter\.$/, (_, name) => `${name}: No answer twice. The server keeps trying every 6 hours.`],
  [/^(.+): Der Shop lässt die Abfrage nicht zu \((\d+)\)\. So kommt kein Hinweis\.$/, (_, name, status) => `${name}: The shop does not allow the check (${status}). You will get no hint this way.`],
  [/^(.+): Zweimal antwortete die Seite mit Fehler (\d+)\. Der Server versucht es alle 6 Stunden weiter\.$/, (_, name, status) => `${name}: The page answered with error ${status} twice. The server keeps trying every 6 hours.`],
  [/^Der API-Schlüssel für (.+) wurde abgelehnt\. Trag unter Einstellungen → Programme einen neuen ein und versuch es dann noch einmal\.$/, (_, n) => `The API key for ${n} was rejected. Enter a new one under Settings → Programs, then try again.`],
  [/^Ich bin gerade abgemeldet\. Melde mich unter Einstellungen → Programme kurz neu an\.$/, () => 'I am signed out right now. Sign me in again briefly under Settings → Programs.'],
  [/^(.+?) ist nicht mehr angemeldet\. Melde dich unter Einstellungen → Programme neu an\.$/, (_, name) => `${name} is signed out. Sign in again under Settings → Programs.`],
  [/^(.+?) ist auf dem Server nicht installiert\.$/, (_, name) => `${name} is not installed on the server.`],
  [/^Anmeldung konnte nicht starten: ([^\n]+)$/, (_, why) => `The sign-in could not start: ${why}`],
  [/^Installation konnte nicht starten: ([^\n]+)$/, (_, why) => `The installation could not start: ${why}`],
  [/^Das Programm „(.+)“ kenne ich nicht\. Wähl in den Einstellungen ein anderes\.$/, (_, name) => `I do not know the program “${name}”. Choose another one in Settings.`],
  [/^Die Anmeldung hat nicht geklappt \(([^\n]+)\)\. Versuch es gleich nochmal\.$/, (_, why) => `The sign-in did not work (${why}). Try again in a moment.`],
  [/^Die Installation hat nicht geklappt \(([^\n]+)\)\. Versuch es gleich nochmal\.$/, (_, why) => `The installation did not work (${why}). Try again in a moment.`],
  [/^Für Diktieren ist nicht genug Platz auf dem Server\. Es braucht (\d+) GB\.$/, (_, gb) => `There is not enough space on the server for dictation. It needs ${gb} GB.`],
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
  // onepassword.rs card_text: the login belongs to another website than the page
  [/^Achtung: Der Eintrag „([\s\S]+)“ (?:hat in 1Password keine Website|gehört zu (.+)), die Seite ist aber (\S+)\. Trotzdem mit dem Login aus 1Password anmelden\?$/, (_, title, hosts, page) => `Warning: The item “${title}” ${hosts ? `belongs to ${hosts}, but` : 'has no website in 1Password, and'} the page is ${page}. Sign in with the login from 1Password anyway?`],
  [/^Dort wurde nicht nachgesehen: ([\s\S]+)$/, (_, why) => `It was not searched: ${serverText(why)}`], // vault.rs: the line "1Password" above a secure form
  [/^Eintrag „(.+)“ in 1Password$/, (_, title) => `Item “${title}” in 1Password`],
  [/^Skill „(.+)“\. Die alte Fassung geht verloren\.$/, (_, name) => `Skill “${name}”. The old version is lost.`], // learn_api.rs
  [/^Die Routine liest jetzt (\S+)\.$/, (_, email) => `The routine now reads ${email}.`],
  [/^Verbunden ist eine andere Adresse\. Die Routine wartet, bis (\S+) wieder verbunden ist\.$/, (_, email) => `Another address is connected. The routine waits until ${email} is connected again.`],
  [/^Im Chat von (.+) liegt eine Karte zum Verbinden\. Danach geht die Routine von selbst weiter\.$/, (_, name) => `The card to connect it is in the chat of ${name}. After that the routine goes on by itself.`],
  [/^(\S+) hat die Karte abgelehnt\. Nimm eine andere Karte in der neuen Bezahlkarte\.$/, (_, domain) => `${domain} declined the card. Use another card in the new pay card.`],
  [/^(\S+) hat die Zahlung abgelehnt\.$/, (_, domain) => `${domain} declined the payment.`],
  [/^(\S+) will eine Bestätigung \(zum Beispiel 3-D Secure\)\. Der Server kann das nicht; prüf die Bestellung selbst\.$/, (_, domain) => `${domain} wants a confirmation (for example 3-D Secure). The server cannot do that; please check the order yourself.`],
  [/^(.+) Bezahl bitte selbst auf dem Bildschirm\.$/, (_, why) => `${payReason(why)} Please pay yourself on the screen.`],
  [/^Der Kauf bei (\S+) läuft nicht allein: (.+) Du bekommst eine neue Bezahlkarte\.$/, (_, domain, why) => `The purchase at ${domain} does not run by itself: ${payReason(why)} You get a new pay card.`],
  [/^Gekauft für (-?\d+,\d\d \S+)$/, (_, price) => `Bought for ${price}`],
  [/^(\S+), Bestellung Nr\. (\S+)$/, (_, domain, no) => `${domain}, order no. ${no}`],
  [/^Die Routine „(.+)“ darf nicht mehr selbst kaufen\.$/, (_, name) => `The routine “${name}” may no longer buy on its own.`],
  [/^(.+): bei (-?\d+,\d\d) oder weniger \(Währung des Shops\)$/, (_, name, price) => `${name}: at ${price} or less (currency of the shop)`], // shop/watch.rs: a watch's goal
  [/^(.+): bei (-?\d+,\d\d \S+) oder weniger$/, (_, name, price) => `${name}: at ${price} or less`], // the same line of older versions
  [/^Deine Bank wartet noch auf dich: Bestätige die Zahlung (?:bei (\S+) im Browser|(auf dem Live-Bildschirm)) oder in deiner Banking-App\. Gesamt (.+) bei (\S+)\. Tipp danach auf Erledigt\.$/, (_, site, _screen, total, domain) => `Your bank is still waiting for you: confirm the payment ${site ? `at ${site} in your browser` : 'on the live screen'} or in your banking app. Total ${total} at ${domain}. Then tap Done.`],
  [/^Bezahl (?:bei (\S+) im Browser|(auf dem Live-Bildschirm))\. Prüf: Gesamt (.+) bei (\S+)\. Tipp danach auf Erledigt\.$/, (_, site, _screen, total, domain) => `Pay ${site ? `at ${site} in your browser` : 'on the live screen'}. Check: total ${total} at ${domain}. Then tap Done.`], // shop/pay_a.rs show_handoff
  [/^(.+): wenn wieder da$/, (_, name) => `${name}: when back in stock`],
  [/^(.+): (?:Jetzt (-?\d+,\d\d \S+)|Wieder da)$/, (_, name, price) => `${name}: ${price ? `now ${price}` : 'back in stock'}`], // shop/watch.rs: a hit
  [/^(\d+) Mails aus der Zeit ohne Verbindung\.$/, (_, n) => `${n} emails from the time without a connection.`],
  [/^Mindestens (\d+) Mails aus der Zeit ohne Verbindung\.$/, (_, n) => `At least ${n} emails from the time without a connection.`],
  [/^(.+?): (?:Zu viele Mails auf einmal\. Einige werden nicht bearbeitet|zu viele Mails auf einmal, einige warten nicht)\.$/, (_, name) => `${name}: Too many emails at once. Some will not be handled.`], // the second wording: older versions
  [/^(.+?): Mails von dir selbst zählen nicht, teste von einer anderen Adresse\.$/, (_, name) => `${name}: emails from yourself do not count, test from another address.`],
  [/^(\d+) (?:neue Einträge|neuer Eintrag)$/, (_, n) => `${n} new ${n === '1' ? 'entry' : 'entries'}`], // learn_api.rs: "1 neuer Eintrag", "3 neue Einträge"
  // delegation.rs `closing_reason_with`: why a handoff ended, then what the Orbi had. Before the reasons, which match to the end.
  [/^([\s\S]+?)\n\nDas hatte ([^\n]+) schon:\n([\s\S]+)$/, (_, why, name, had) => `${serverText(why)}\n\n${name} already had this:\n${had}`],
  [/^Die Gruppe wurde gestoppt\.$/, () => 'The group was stopped.'],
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
  [/^Ich (lösche|speichere|bearbeite|öffne) (?:die Datei (.+)|(eine geschützte Datei)|eine Datei)$/, (_, verb, name, protectedFile) => `I’m ${OWN_VERBS[verb]} ${name ? `the file ${name}` : protectedFile ? 'a protected file' : 'a file'}`],
  [/^Ich kümmere mich um (.+) …$/, (_, topic) => `I’m on ${topic} …`],
  [/^Ich bin auf der Suche nach (.+) …$/, (_, topic) => `I’m looking for ${topic} …`],
  [/^Ich bin noch bei „(.+)“ …$/, (_, query) => `Still on “${query}” …`],
  [/^Ich frage (?!einen |dich )(.+)$/, (_, name) => `I’m asking ${name}`],
  [/^Ich schaue auf (\S+) nach$/, (_, host) => `I’m checking ${host}`],
  [/^Ich suche im Internet nach „(.+)“$/, (_, query) => `I’m searching the web for “${query}”`],
  [/^Öffnet die Webseite (\S+)$/, (_, host) => `Opening the web page ${host}`],
  [/^Sucht im Internet nach „(.+)“$/, (_, query) => `Searching the web for “${query}”`],
  // What an approval card says it does (crates/approvals), the command or target after it.
  [/^([\s\S]+) Die alte Fassung lässt sich nicht vorher sichern\.$/, (_, card) => `${serverText(card)} The old version cannot be saved first.`], // lib.rs old_content_is_lost
  [/^([\s\S]+) Was es genau tut, zeigt sich erst beim Ausführen\.$/, (_, card) => `${serverText(card)} What exactly it does shows only when it runs.`], // lib.rs unsure
  // approvals: private.rs
  [/^Startet nach dem Lesen privater Daten das Skript ([\s\S]+), das ins Netz geht$/, (_, path) => `Starts the script ${path}, which goes online, after reading private data`],
  [/^Lädt nach dem Lesen privater Daten eine Seite bei (\S+), mitgeschickt: ([\s\S]+)$/, (_, host, what) => `Loads a page from ${host} after reading private data, sent along: ${SENT_ALONG[what] || what}`],
  [/^Schickt nach dem Lesen privater Daten etwas an ([\s\S]+)$/, (_, to) => `Sends something to ${to} after reading private data`], // server: approval_review.rs
  [/^Kurzbefehl „(.+)“ (kann Geld ausgeben|veröffentlicht|sendet in deinem Namen|löscht)$/, (_, name, does) => `Shortcut “${name}” ${SHORTCUTS[does]}`], // mac.rs
  [/^Legt Orbi „(.+)“ an$/, (_, name) => `Creates the Orbi “${name}”`],
  [/^Lädt ein zu Termin „(.+)“ in „(.+)“$/, (_, title, calendar) => `Invites people to “${title}” in “${calendar}”`],
  [/^Sendet über (\S+): ([\s\S]*)$/, (_, channel, body) => `Sends by ${channel}: ${body}`],
  [/^Liest private Daten \(([^)]*)\)(?:: ([\s\S]*))?$/, (_, stores, rest) => `Reads private data (${storeNames(stores)})${rest === undefined ? '' : `: ${rest}`}`],
  [/^Schickt (Zugangsdaten|private Daten) von deinem Mac \(([^)]*)\) an einen anderen Rechner(?:: ([\s\S]*))?$/, (_, what, stores, rest) => `Sends ${what === 'Zugangsdaten' ? 'login details' : 'private data'} from your Mac (${storeNames(stores)}) to another computer${rest === undefined ? '' : `: ${rest}`}`],
  [/^Schickt (Zugangsdaten|private Daten)( von deinem Mac)?(?: \(([^)]*)\))? an ([\s\S]+)$/, (_, what, mac, names, to) => `Sends ${what === 'Zugangsdaten' ? 'login details' : 'private data'}${mac ? ' from your Mac' : ''}${names ? ` (${storeNames(names)})` : ''} to ${to === 'einen anderen Rechner' ? 'another computer' : to}`],
  [/^Schickt ([^\n]+) an ([^\n]+), Inhalt nicht geprüft$/, (_, what, to) => `Sends ${what.replace(/^ein Archiv/, 'an archive')} to ${to === 'einen anderen Rechner' ? 'another computer' : to}, contents not checked`],
  [/^Liest Zugangsdaten auf deinem Mac \(([^)]*)\)(?:: ([\s\S]*))?$/, (_, stores, rest) => `Reads login details on your Mac (${storeNames(stores)})${rest === undefined ? '' : `: ${rest}`}`],
  // Why a handoff ended without an answer (chat/handoff.rs, runner.rs). Last: a name may hold spaces, so these match widely.
  [/^([^.:]+) wurde gestoppt\.$/, (_, name) => `${name} was stopped.`],
  [/^([^.:]+) wurde pausiert\.$/, (_, name) => `${name} was paused.`],
  [/^([^.:]+) wurde gelöscht\.$/, (_, name) => `${name} was deleted.`],
  [/^([^.:]+) hat ohne Text geantwortet\.$/, (_, name) => `${name} answered without text.`],
  [/^([^.:]+) ist fehlgeschlagen\.$/, (_, name) => `${name} failed.`],
  [/^([^.:]+) hat nicht rechtzeitig geantwortet\.$/, (_, name) => `${name} did not answer in time.`],
];
/** True when `text` is one of the server's fixed lines (whatever the language of the page). */
export function knownServerLine(text) {
  const line = String(text ?? '').trim();
  return Object.hasOwn(EXACT, line) || SERVER_LINES.some(([pattern]) => pattern.test(line));
}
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
