// Language of the two app pages (index.html, drag-helper.html): German on a German Mac, English
// otherwise. Same pattern as crates/server/assets/core/i18n.js, which these pages cannot import.
// Load this at the END of <body>, before the page script, so the markup is translated first.
// The page script takes what it needs: const { t, native } = window.i18n;
(() => {
const lang = navigator.language?.toLowerCase().startsWith('de') ? 'de' : 'en';
document.documentElement.lang = lang;

/** The text in the page language: t('Zurück', 'Back'). */
const t = (de, en) => (lang === 'en' ? en : de);

/**
 * Texts from the Rust commands (provision.rs, connection.rs, main.rs, install-server.sh) are German.
 * In English the known ones are shown in English; anything else stays as it is. Match on the
 * original text first (e.g. /Passwort/), then translate.
 */
const NATIVE_LINES = [
  // connection.rs, main.rs
  [/^Die gespeicherte Verbindung ist ungültig: ([\s\S]+)$/, (_, e) => `The saved connection is not valid: ${e}`],
  [/^Der Server-Port muss zwischen 1 und 65535 liegen$/, () => 'The port must be a number between 1 and 65535.'],
  [/^Die Verbindung ist gerade belegt$/, () => 'The connection is busy right now.'],
  [/^SSH-Verbindung unterbrochen$/, () => 'The SSH connection was interrupted.'],
  [/^Der Server nimmt den Mac-Zugriff nicht an\. Verbinde dich als root oder aktualisiere den Server\.$/, () => 'The server does not accept Mac access. Connect as root or update the server.'],
  [/^Der Mac-Zugriff ließ sich nicht einrichten\. Beende OrbitBot und öffne es erneut\.$/, () => 'Mac access could not be set up. Quit OrbitBot and open it again.'],
  [/^Die Verbindung wurde abgebrochen$/, () => 'The connection was cancelled.'],
  [/^Kein ausstehendes Server-Update\.$/, () => 'There is no pending server update.'],
  [/^Server aktualisieren$/, () => 'Update server'],
  [/^Dieser Server läuft nicht auf dem Standardanschluss 7420\. Aktualisiere ihn direkt auf dem Server\.$/, () => 'This server does not use the default port 7420. Update it directly on the server.'],
  [/^SHA-256 konnte nicht berechnet werden\.$/, () => 'Could not calculate the SHA-256 checksum.'],
  [/^Der App-Datenordner darf keine Verknüpfung sein\.$/, () => 'The app data folder cannot be a symbolic link.'],
  [/^SSH konnte nicht gestartet werden: ([\s\S]+)$/, (_, e) => `SSH could not start: ${e}`],
  [/^SSH-Verbindung fehlgeschlagen \(([\s\S]+)\)$/, (_, e) => `SSH connection failed (${e})`],
  [/^SSH-Verbindung fehlgeschlagen: ([\s\S]+)$/, (_, e) => `SSH connection failed: ${e}`],
  [/^Der Server antwortet nicht auf dem angegebenen Port$/, () => 'The server does not answer on this port.'],
  [/^Kein freier lokaler Port für den SSH-Tunnel: ([\s\S]+)$/, (_, e) => `No free local port for the SSH tunnel: ${e}`],
  [/^Gib ein SSH-Ziel ein, zum Beispiel einen Host aus ~\/\.ssh\/config$/, () => 'Enter an SSH target, for example a host from ~/.ssh/config.'],
  [/^Diese Seite darf den App-Befehl (\S+) nicht nutzen$/, (_, c) => `This page may not use the app command ${c}.`],
  [/^Die Einstellungen sind gerade belegt$/, () => 'The settings are busy right now.'],
  [/^Für den lokalen Server brauchst du einen Mac mit Apple-Chip\.$/, () => 'The local server requires a Mac with Apple silicon.'],
  [/^Für den lokalen Server brauchst du 8 GB Arbeitsspeicher\.$/, () => 'The local server requires 8 GB of memory.'],
  [/^Für den lokalen Server brauchst du 30 GB freien Speicher\.$/, () => 'The local server requires 30 GB of free storage.'],
  [/^Lima wird geladen \((\d+) MB\)\.$/, (_, mb) => `Downloading Lima (${mb} MB).`],
  [/^Ubuntu wird gestartet\.$/, () => 'Starting Ubuntu.'],
  [/^Ubuntu wird geladen \((\d+) MB\)\.$/, (_, mb) => `Downloading Ubuntu (${mb} MB).`],
  [/^Die Lima-Prüfsumme stimmt nicht\.$/, () => 'The Lima checksum does not match.'],
  [/^Lima konnte nicht heruntergeladen werden\.$/, () => 'Could not download Lima.'],
  [/^Der lokale Serverordner darf keine Verknüpfung sein\.$/, () => 'The local server folder cannot be a symbolic link.'],
  [/^RAM unbekannt$/, () => 'Could not determine the amount of memory.'],
  [/^Freier Speicher unbekannt$/, () => 'Could not determine the available disk space.'],
  [/^Der eigene Computer für deine Orbis startet auf macOS (\d+) nicht\. Er ist für macOS 26 oder neuer gebaut\. Aktualisiere deinen Mac oder nimm „Direkt auf diesem Mac“\.$/, (_, v) => `The computer for your Orbis does not start on macOS ${v}. It is built for macOS 26 or newer. Update your Mac or choose “Directly on this Mac”.`],
  [/^Lima meldet keinen SSH-Port\.$/, () => 'Lima did not report an SSH port.'],
  [/^SSH-Eingabe fehlt$/, () => 'SSH input is missing.'],
  [/^Der VM-Schlüssel konnte nicht eingerichtet werden\.$/, () => 'Could not set up the virtual machine key.'],
  [/^Eine Server-Aktion läuft bereits\.$/, () => 'A server operation is already in progress.'],
  [/^Auf diesem Anschluss ist kein laufender OrbitBot-Server erreichbar\.$/, () => 'No running OrbitBot server is reachable on this port.'],
  [/^Der Server ist erreichbar\. Seine Ersteinrichtung ist noch nicht abgeschlossen\.$/, () => 'The server is reachable. Its initial setup is still incomplete.'],
  // host.rs (straight on this Mac): in the app's language, which can differ from this page's
  [/^Dafür müssen auf deinem Mac 3 GB frei sein\.$/, () => 'This needs 3 GB of free storage on your Mac.'],
  [/^Auf deinem Mac ist kein Anschluss für OrbitBot frei\.$/, () => 'No port is free for OrbitBot on your Mac.'],
  [/^Ein Teil von OrbitBot fehlt in dieser App\. Lade die App neu herunter\.$/, () => 'Part of OrbitBot is missing in this app. Download the app again.'],
  [/^OrbitBot wurde verschoben\. Öffne es neu\.$/, () => 'OrbitBot was moved. Open it again.'],
  [/^Zieh OrbitBot zuerst in den Ordner „Programme“ und öffne es dort\.$/, () => 'First drag OrbitBot into the “Applications” folder and open it there.'],
  [/^Der Ordner \.orbitbot-mac darf keine Verknüpfung sein\.$/, () => 'The folder .orbitbot-mac cannot be a symbolic link.'],
  [/^Ein früherer Start von OrbitBot läuft noch\. Starte deinen Mac neu\.$/, () => 'An earlier start of OrbitBot is still running. Restart your Mac.'],
  [/^OrbitBot wurde unerwartet beendet und startet gleich neu\.$/, () => 'OrbitBot ended unexpectedly and restarts in a moment.'],
  // provision.rs
  [/^Schlüssel konnte nicht erstellt werden(?:: ([\s\S]+))?$/, (_, e) => `The key could not be created${e ? `: ${e}` : ''}.`],
  [/^Gib die IP-Adresse deines Servers ein, zum Beispiel (\S+)$/, (_, ip) => `Enter your server’s IP address, for example ${ip}.`],
  [/^Der Benutzername ist ungültig$/, () => 'The username is not valid.'],
  [/^Der SSH-Port muss zwischen 1 und 65535 liegen$/, () => 'The port must be a number between 1 and 65535.'],
  [/^Gib das Root-Passwort deines Servers ein$/, () => 'Enter your server’s root password.'],
  [/^Das Passwort stimmt nicht\. Du findest oder änderst es auf der Webseite deines Server-Anbieters\.$/, () => 'The password is wrong. You can find or change it on your server provider’s website.'],
  [/^Dieser Server nimmt kein Passwort an, nur SSH-Schlüssel, und keiner von deinem Mac passt\. Hinterlege beim Anbieter den Schlüssel deines Macs und lass das Passwort leer\. Hat der Schlüssel eine Passphrase oder liegt er in einer eigenen Datei, gib vorher im Programm „Terminal“ „ssh-add“ ein, ein Leerzeichen und den Pfad der Schlüsseldatei\.$/, () => 'This server accepts no password, only SSH keys, and none on your Mac fits. Add your Mac’s key at your provider and leave the password empty. If the key has a passphrase or is in a file of its own, first enter “ssh-add” in the app “Terminal”, a space and the path of the key file.'],
  [/^Dieser Server lässt root nicht hinein\. Installiere OrbitBot dort im Terminal, wie in der Anleitung unter „A server without root sign-in“, oder nimm einen Server, der root zulässt\.$/, () => 'This server does not let root in. Install OrbitBot there in a terminal, as described in the install guide under “A server without root sign-in”, or take a server that allows root.'],
  [/^Dieser Server lässt root nicht hinein\. Trage unter „Erweitert“ den Benutzer ein, mit dem du dich sonst auf dem Server anmeldest\.$/, () => 'This server does not let root in. Under “Advanced”, enter the user you normally sign in with on the server.'],
  [/^Dein Server will zuerst ein neues Passwort\. /, () => 'Your server wants a new password first. Open the app “Terminal”, enter “ssh root@” followed by the IP address, sign in and set the new password. Then enter it here.'],
  [/^Der Server antwortet nicht\. Prüfe die IP-Adresse, ob der Server läuft und ob die Firewall bei deinem Anbieter den SSH-Port \(meist 22\) erlaubt\.$/, () => 'The server does not answer. Check the IP address, that the server is running and that your provider’s firewall allows the SSH port (usually 22).'],
  [/^Der Server lehnt die Verbindung ab\. Prüfe den SSH-Port \(meist 22\)\.$/, () => 'The server refuses the connection. Check the port (usually 22).'],
  [/^Diese Adresse gibt es nicht\. Prüfe die IP-Adresse\.$/, () => 'This address does not exist. Check the IP address.'],
  [/^Der Server hat sich verändert\. Wenn du ihn neu aufgesetzt hast, klicke unten auf „Server wurde neu aufgesetzt: trotzdem verbinden“\.$/, () => 'The server has changed. If you set it up again, click “Server was set up again: connect anyway” below.'],
  [/^Die Verbindung zum Server hat nicht geklappt\.$/, () => 'Could not connect to the server.'],
  [/^Die Verbindung zum Server hat nicht geklappt \(([\s\S]+)\)\.$/, (_, e) => `Could not connect to the server (${e}).`],
  [/^Der Server hat unerwartet geantwortet$/, () => 'The server answered in an unexpected way.'],
  [/^OrbitBot braucht einen Server mit x86-64- oder ARM64-Prozessor \(dieser hat (.+)\)\.$/, (_, a) => `OrbitBot needs a server with an x86-64 or ARM64 processor (this one has ${a}).`],
  [/^OrbitBot braucht Ubuntu 24\.04 oder neuer\. Wähle bei deinem Anbieter „Ubuntu 24\.04“ als Betriebssystem\.$/, () => 'OrbitBot needs Ubuntu 24.04 or newer. Choose “Ubuntu 24.04” as the operating system at your provider.'],
  [/^Melde dich mit dem Benutzer root an\. Lässt dein Server das nicht zu, installiere OrbitBot dort im Terminal, wie in der Anleitung unter „A server without root sign-in“\.$/, () => 'Sign in as the user root. If your server does not allow that, install OrbitBot there in a terminal, as described in the install guide under “A server without root sign-in”.'],
  [/^Die App kann diesen Server nur als root aktualisieren\. Verbinde dich als root oder aktualisiere ihn direkt auf dem Server\.$/, () => 'The app can update this server only as root. Connect as root, or update it directly on the server.'],
  [/^Das Server-Paket fehlt in dieser App\. Lade die App neu herunter\.$/, () => 'The server package is missing in this app. Download the app again.'],
  [/^Das Hochladen hat nicht geklappt \(([\s\S]*)\)\.$/, (_, e) => `The upload did not work (${e}).`],
  [/^Auf dem Server ist kein Speicherplatz mehr frei\. Lösche dort, was du nicht brauchst, und versuche es noch einmal\.$/, () => 'The server has no free disk space left. Delete what you do not need there, then try again.'],
  [/^Die Installation ist abgebrochen\. Versuche es noch einmal\. \(([\s\S]*)\)$/, (_, e) => `The installation was stopped. Try again. (${e})`],
  [/^Die Installation ist abgebrochen\. ([\s\S]+)$/, (_, e) => `The installation was stopped. ${native(e)}`],
  // the reasons share/deploy/install-server.sh names itself (`fail`)
  [/^Port (\d+) wird auf dem Server schon von einem anderen Programm benutzt \((.*)\)\. Beende es zuerst\.$/, (_, p, n) => `Another program on the server already uses port ${p} (${n}). Stop it first.`],
  [/^Auf dem Server sind nur (\d+ [GM]B) frei\. OrbitBot braucht (\d+ [GM]B)\.$/, (_, f, n) => `The server has only ${f} of free disk space. OrbitBot needs ${n}.`],
  [/^Der Server hat nur (\d+) MB Arbeitsspeicher\. OrbitBot braucht mindestens 2 GB, besser 4 GB\.$/, (_, mb) => `The server has only ${mb} MB of memory. OrbitBot needs at least 2 GB, better 4 GB.`],
  [/^OrbitBot läuft auf diesem Server mit dem Konto „(.*)“\. Installiere es mit demselben Konto\.$/, (_, u) => `OrbitBot runs with the account “${u}” on this server. Install it with the same account.`],
  [/^Der SSH-Dienst des Servers nimmt die Einstellungen von OrbitBot nicht an\.$/, () => 'The server’s SSH service does not accept OrbitBot’s settings.'],
  [/^Das Update ließ sich nicht vorbereiten\. Prüfe den freien Speicher auf dem Server\. Es bleibt bei der bisherigen Version\.$/, () => 'The update could not be prepared. Check the free storage of the server. The version before stays.'],
  [/^Auf dem Server läuft schon eine Installation\. Warte ein paar Minuten und versuche es noch einmal\.$/, () => 'An installation is already running on the server. Wait a few minutes and try again.'],
  [/^Die neue Version antwortet nach dem Start nicht(?: \(([\s\S]+)\))?\. Die bisherige Version läuft wieder, mit deinen Daten\.$/, (_, e) => `The new version does not answer after the start${e ? ` (${e})` : ''}. The version before runs again, with your data.`],
  [/^OrbitBot antwortet nach dem Start nicht(?: \(([\s\S]+)\))?\.$/, (_, e) => `OrbitBot does not answer after the start${e ? ` (${e})` : ''}.`],
  // progress lines (provision.rs, share/deploy/install-server.sh)
  [/^App mit dem Server verbinden$/, () => 'Connect the app to the server'],
  [/^Mit dem Server verbinden$/, () => 'Connect to the server'],
  [/^OrbitBot hochladen$/, () => 'Upload OrbitBot'],
  [/^OrbitBot installieren$/, () => 'Install OrbitBot'],
  [/^Dienst einrichten$/, () => 'Set up the service'],
  [/^OrbitBot starten$/, () => 'Start OrbitBot'],
];
const native = text => {
  if (lang !== 'en' || !text) return text;
  const line = String(text).trim();
  for (const [pattern, english] of NATIVE_LINES) {
    const match = pattern.exec(line);
    if (match) return english(...match);
  }
  return text;
};

/**
 * Static markup carries its English in attributes: `data-en` (the element's own text; nested
 * markup stays, only its first text node changes), `data-en-title`, `data-en-label`
 * (aria-label) and `data-en-placeholder`.
 */
if (lang === 'en') {
  document.querySelectorAll('[data-en]').forEach(element => {
    const text = [...element.childNodes].find(node => node.nodeType === Node.TEXT_NODE && node.data.trim());
    if (text) text.data = element.dataset.en;
    else element.textContent = element.dataset.en;
  });
  document.querySelectorAll('[data-en-title]').forEach(element => { element.title = element.dataset.enTitle; });
  document.querySelectorAll('[data-en-label]').forEach(element => { element.setAttribute('aria-label', element.dataset.enLabel); });
  document.querySelectorAll('[data-en-placeholder]').forEach(element => { element.placeholder = element.dataset.enPlaceholder; });
}

// Local setup uses the same installer as a remote machine. Keep actionable Mac
// requirements, but don't send people looking for a server address or password.
// `kind` 'native' is OrbitBot straight on this Mac: its texts (host.rs) already say what to do.
const localError = (message, kind = 'local') => {
  const line = String(message).trim();
  // The installer names its reason; before the checks below, which would read its numbers as theirs.
  const space = /^Die Installation ist abgebrochen\. Auf dem Server sind nur (\d+ [GM]B) frei\. OrbitBot braucht (\d+ [GM]B)\.$/.exec(line);
  if (space) return t(`OrbitBots Computer auf deinem Mac hat nur noch ${space[1]} frei. Er braucht ${space[2]}.`, `OrbitBot’s computer on your Mac has only ${space[1]} left. It needs ${space[2]}.`);
  if (/^Auf dem Server ist kein Speicherplatz mehr frei\./.test(line)) return t('OrbitBots Computer auf deinem Mac hat keinen Speicherplatz mehr frei.', 'OrbitBot’s computer on your Mac has no free space left.');
  if (/^(Die Installation ist abgebrochen|Auf dem Server läuft schon eine Installation)\./.test(line)) return native(line);
  if (/Apple-Chip|Apple silicon/.test(line)) return t('Du brauchst einen Mac mit Apple-Chip.', 'You need a Mac with Apple silicon.');
  if (/8 GB/.test(line)) return t('Dein Mac braucht mindestens 8 GB Arbeitsspeicher.', 'Your Mac needs at least 8 GB of memory.');
  if (/30 GB/.test(line)) return t('Auf deinem Mac müssen 30 GB frei sein.', 'Your Mac needs 30 GB of free storage.');
  // Problems the person fixes on the Mac (provision.rs, lima.rs, main.rs) name "Server" too: keep
  // what to do, in Mac words, before the connection catch-all below turns them into "try again".
  if (/^Das Server-Paket fehlt/.test(line)) return t('Ein Teil von OrbitBot fehlt in dieser App. Lade die App neu herunter.', 'Part of OrbitBot is missing in this app. Download the app again.');
  if (/^Der lokale Serverordner darf keine Verknüpfung sein/.test(line)) return t('Der Ordner für OrbitBot auf deinem Mac darf keine Verknüpfung sein.', 'OrbitBot’s folder on your Mac cannot be a symbolic link.');
  if (/^(Ubuntu|Lima) konnte nicht heruntergeladen werden/.test(line)) return t('Der Download ist abgebrochen. Prüfe dein Internet und versuche es erneut. Was schon geladen ist, bleibt.', 'The download was interrupted. Check your internet and try again. What is already loaded stays.');
  if (/^Eine Server-Aktion läuft/.test(line)) return t('OrbitBot richtet gerade schon etwas ein. Warte kurz und versuche es dann erneut.', 'OrbitBot is already setting something up. Wait a moment, then try again.');
  if (kind === 'native') {
    // The title above says this already.
    if (/^OrbitBot (konnte auf diesem Mac nicht starten|could not start on this Mac)\.$/.test(line)) return t('Versuche es erneut. Klappt es wieder nicht, starte deinen Mac neu.', 'Try again. If it fails again, restart your Mac.');
    return native(line);
  }
  if (/Server|SSH|timed out|No route/i.test(line)) return t('Der lokale Bereich antwortet nicht. Versuche es erneut.', 'The local environment is not responding. Try again.');
  return native(line);
};

window.i18n = { lang, t, native, localError };
})();
