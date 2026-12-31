import { beforeAll, describe, expect, it, vi } from 'vitest';
import { inEnglish } from './language.js';

// In English the fixed German lines the server writes itself (runner.rs and its child modules, group.rs, status.rs, auth.rs, vault.rs) show in English.
// The tests read the Rust sources, so a new fixed line that is not translated fails here.
const sources = import.meta.glob('../../../crates/server/src/{runner,approval_cards,delegation,group_run,group,status,auth,vault,memory_summary}.rs', { query: '?raw', import: 'default', eager: true });
const rust = name => Object.entries(sources).find(([file]) => file.endsWith(`/${name}.rs`))[1];
const withoutTests = raw => raw.split('#[cfg(test)]')[0];
const RUNNER = ['runner', 'approval_cards', 'delegation', 'group_run']; // runner.rs and the child modules that hold parts of it
const sample = text => text.replace(/\{when\}/g, 'um 10:00').replace(/\{mins\}/g, '5').replace(/\{\w*\}/g, 'x');
const GERMAN = /[äöüß]|\b(der|die|das|nicht|ist|und|ein|eine|dich|dir|deine|deinen|deinem|einen|einem|einer|im|an)\b/i;

let english;
let german;
let englishError;
let englishPair;
beforeAll(async () => {
  vi.resetModules();
  await inEnglish(async () => {
    english = await import('../../../crates/server/assets/core/i18n.js');
    englishError = (await import('../../../crates/server/assets/core/ui.js')).germanError;
    englishPair = await import('../../../crates/server/assets/pair-items.js');
  });
  vi.resetModules();
  german = await import('../../../crates/server/assets/core/i18n.js?german'); // its own module: the language is read once at load
});

describe('serverText in English', () => {
  const lines = () => {
    const found = new Set();
    const group = rust('group');
    const runner = RUNNER.map(name => withoutTests(rust(name))).join('\n');
    for (const match of group.matchAll(/pub const (?:FAILED|LIMIT|INTERRUPTED): &str =\s*"([^"]+)"/g)) found.add(match[1]);
    // `self.say(&id, "…", …)`, also over several lines and inside format!(…)
    for (const match of runner.matchAll(/\.say\(\s*&?[\w.]+,\s*(?:&format!\(\s*)?"([^"]+)"/g)) found.add(match[1]);
    for (const match of runner.matchAll(/let text = "([^"]+)";\s*self\.say/g)) found.add(match[1]);
    // status.rs: every sentence that starts with a capital letter and has two words (verbs alone are filled in by `file(…)`)
    for (const match of withoutTests(rust('status')).matchAll(/"([A-ZÄÖÜ][^"{}\\]* [^"{}\\]*)"/g)) found.add(match[1]);
    for (const match of withoutTests(rust('status')).matchAll(/"([A-ZÄÖÜ][^"\\]*\{\w+\}[^"\\]*)"/g)) found.add(match[1]);
    // memory_summary.rs: the errors of the memory summary reach the settings window
    for (const match of withoutTests(rust('memory_summary')).matchAll(/(?:"|format!\(\s*")((?:Für die|Es läuft|Die Zusammenfassung)[^"]+)"/g)) found.add(match[1].replace(/\s*\\\n\s*/g, ' '));
    // auth.rs, vault.rs: errors that reach the UI
    for (const name of ['auth', 'vault']) {
      for (const match of withoutTests(rust(name)).matchAll(/(?:Err\(|map_err\(\|e\| format!\(|ok_or_else\(\|\| )\s*"([^"]*(?:[äöüß]| nicht | ist )[^"]*)"/g)) found.add(match[1]);
    }
    return [...found].map(sample).filter(line => GERMAN.test(line) && !/^(?:Gestoppt|Okay, ich hab gestoppt)[.:] x/.test(line));
  };

  it('finds the fixed lines in the Rust sources', () => {
    expect(lines().length).toBeGreaterThan(50);
  });

  it('translates every fixed server line', () => {
    const untranslated = lines().filter(line => english.serverText(line) === line);
    expect(untranslated).toEqual([]);
  });

  it('keeps German exactly as it is', () => {
    for (const line of lines()) expect(german.serverText(line)).toBe(line);
  });

  it('translates the wait for the setup of the server', () => {
    const [, line] = /const SETUP_BUILDS: &str =\s*"([^"]+)"/.exec(rust('auth'));
    expect(english.serverText(line)).toBe('The setup of the server is still running and loads this right now. Try again when it is through.');
  });


  it('translates the lines with a number, a time or a name', () => {
    expect(english.serverText('Gestoppt. 1 wartende Nachricht verworfen.')).toBe('Stopped. 1 waiting message dropped.');
    expect(english.serverText('Gestoppt: 3 wartende Nachrichten verworfen.')).toBe('Stopped. 3 waiting messages dropped.');
    expect(english.serverText('Okay, ich hab gestoppt. 1 wartende Nachricht verworfen.')).toBe('Okay, I stopped. 1 waiting message dropped.');
    expect(english.serverText('Das hat länger als 30 Minuten gedauert, deshalb hab ich aufgehört. Sag Bescheid, wenn ich weitermachen soll.')).toBe('That took longer than 30 minutes, so I stopped. Tell me if I should go on.');
    expect(english.serverText('Das Programm „x“ kenne ich nicht. Wähl in den Einstellungen ein anderes.')).toBe('I do not know the program “x”. Choose another one in Settings.');
    expect(english.serverText('Limit erreicht, geht am 03.12. um 08:30 weiter.')).toBe('Usage limit reached, continues on 03/12 at 08:30.');
    expect(english.serverText('Ich habe das Limit von 30 Minuten für eine Aufgabe erreicht und aufgehört.')).toBe('I reached the limit of 30 minutes for a task and stopped.');
    expect(english.serverText('Öffnet die Datei Bericht.pdf')).toBe('Opening the file Bericht.pdf');
    expect(english.serverText('Löscht eine geschützte Datei')).toBe('Deleting a protected file');
    expect(english.serverText('Sucht im Internet nach „Wetter Berlin“')).toBe('Searching the web for “Wetter Berlin”');
    expect(english.serverText('Der API-Schlüssel für Claude Code wurde abgelehnt. Trag unter Einstellungen → Programme einen neuen ein und versuch es dann noch einmal.')).toBe('The API key for Claude Code was rejected. Enter a new one under Settings → Programs, then try again.');
    expect(english.serverText('Ich bin gerade abgemeldet. Melde mich unter Einstellungen → Programme kurz neu an.')).toBe('I am signed out right now. Sign me in again briefly under Settings → Programs.');
    expect(english.serverText('Gmail ist nicht mehr angemeldet. Melde dich unter Einstellungen → Programme neu an.')).toBe('Gmail is signed out. Sign in again under Settings → Programs.');
  });

  it('translates the lines of delegations, the mailbox card, the login card and the summary', () => {
    expect(english.serverText('Ava war zu lange dran und hat aufgehört.')).toBe('Ava took too long and stopped.');
    expect(english.serverText('Ava ist nicht weitergekommen: Fehler')).toBe('Ava did not get any further: Fehler');
    for (const [why, reason] of [['Ava ist nicht weitergekommen: Fehler', 'Ava did not get any further: Fehler'], ['Ava wurde gestoppt.', 'Ava was stopped.'], ['Ava wurde pausiert.', 'Ava was paused.']]) {
      expect(english.serverText(`${why}\n\nDas hatte Ava schon:\nKapitel 1\n\nKapitel 2`)).toBe(`${reason}\n\nAva already had this:\nKapitel 1\n\nKapitel 2`);
    }
    expect(english.serverText('Ava wurde pausiert, bevor die Aufgabe fertig war.')).toBe('Ava was paused before the task was done.');
    expect(english.serverText('Dein Login für Gmail auf mail.google.com eintragen?')).toBe('Enter your login for Gmail on mail.google.com?');
    expect(english.serverText('Dein Login auf example.com eintragen?')).toBe('Enter your login for example.com?');
    expect(english.serverText('Die Zusammenfassung ist fehlgeschlagen: kaputt')).toBe('The summary failed: kaputt');
    expect(english.serverText('Für „Büro“ ist nichts gespeichert.')).toBe('Nothing is saved for “Büro”.');
    expect(english.serverText('Postfach pausiert')).toBe('Mailbox paused');
    expect(english.serverText('Dort wurde nicht nachgesehen: 1Password antwortet nicht.')).toBe('It was not searched: 1Password does not answer.');
    expect(english.serverText('Dort wurde nicht nachgesehen: invalid token')).toBe('It was not searched: invalid token');
    // The name patterns take one name only, so longer sentences keep their own exact line.
    expect(english.serverText('Ava wurde gestoppt.')).toBe('Ava was stopped.');
    expect(english.serverText('Die Gruppe wurde gestoppt.')).toBe('The group was stopped.');
    expect(english.serverText('Der Befehl lief länger als 30 Sekunden und wurde gestoppt.')).toBe('The command ran longer than 30 seconds and was stopped.');
  });

  it('translates the parts of joined errors and leaves the rest', () => {
    expect(english.serverText('Der Computer ist nicht erreichbar: timeout\n\nUnbekannter Harness "x".')).toBe('The computer is not reachable: timeout\n\nUnknown harness "x".');
    expect(english.serverText('Gestoppt.\n\nEtwas ganz anderes')).toBe('Stopped.\n\nEtwas ganz anderes');
  });

  it('leaves an Orbi\u2019s own words alone, also when they only contain a server line', () => {
    for (const text of ['Gestoppt. Ich mache gleich weiter.', 'Ich sage dir: Gestoppt.', 'Denkt nach, was ich tun soll.', 'Hallo!']) {
      expect(english.serverText(text)).toBe(text);
    }
  });

  it('germanError: a server line is English, unknown German text is the English fallback', () => {
    expect(englishError(new Error('Der Code ist ungültig.'), 'FALLBACK')).toBe('The code is not valid.');
    expect(englishError(new Error('Das ist ein völlig neuer deutscher Satz.'), 'FALLBACK')).toBe('FALLBACK');
  });
});

describe('the sentences on an approval card', () => {
  // Every sentence the checks write (crates/approvals) is read from their source: a new one without English fails here.
  const files = import.meta.glob(['../../../crates/approvals/src/*.rs', '!../../../crates/approvals/src/*tests*.rs'], { query: '?raw', import: 'default', eager: true });
  const code = Object.entries(files).map(([file, raw]) => [file.split('/').at(-1), withoutTests(raw).replace(/^\s*\/\/.*$/gm, '')]);
  // Not a sentence on a card: why a step runs only alone (for the Orbi).
  const ELSEWHERE = ['OrbitBot bedient nur der Nutzer', 'Dialog des Systems', 'Feld für Passwort, Code oder Karte', 'Return kann senden oder bestätigen'];
  const cards = () => [...new Set(code.flatMap(([, raw]) => [...raw.matchAll(/"([A-ZÄÖÜ][^"\\\n]* [^"\\\n]*)"/g)].map(match => match[1])))]
    .filter(line => (GERMAN.test(line) || /^\S+t /.test(line)) && !ELSEWHERE.includes(line) && !line.startsWith('Das läuft ohne'))
    .map(line => line.replace('Liest private Daten ({}){}{how}', 'Liest private Daten (Kontakte): x').replace('Schickt {what}{from}{names} an {to}', 'Schickt Zugangsdaten von deinem Mac (.env) an fremd.example').replace('auf deinem Mac ({labels}){how}', 'auf deinem Mac (SSH-Schlüssel): x').replace('{name}“ {text}', 'x“ löscht').replace('Löscht {thing} endgültig{app}', 'Löscht einen Termin endgültig: Google Calendar').replace('Löscht etwas endgültig{app}{joint}{}', 'Löscht etwas endgültig: Google Calendar, x').replace('{}. Das', 'Öffnet etwas auf deinem Mac. Das').replace(/\{\w*\}/g, 'x'));
  const ways = () => code.find(([file]) => file === 'escape.rs')[1];

  it('are all there in English', () => {
    expect(cards().length).toBeGreaterThan(40);
    expect(cards().filter(line => english.serverText(line) === line)).toEqual([]);
    for (const line of cards()) expect(german.serverText(line)).toBe(line);
  });

  it('also those of the sandbox of the Mac, with what follows them', () => {
    const texts = [...ways().split('fn text(')[1].split('fn bounded')[0].matchAll(/"([^"]+)"/g)].map(match => match[1].replace('{}', 'Musik und TextEdit')).filter(text => text !== ' und ');
    expect(texts.length).toBeGreaterThanOrEqual(9);
    for (const text of texts) {
      const said = english.serverText(text);
      expect(said).not.toBe(text);
      expect(english.serverText(`${text}: open x`)).toBe(`${said}: open x`);
      expect(english.serverText(`${text}. Das läuft ohne den Schutz von OrbitBot und kann an alle deine Daten: open x`)).toBe(`${said}. This runs without OrbitBot’s protection and can reach all your data: open x`);
      expect(english.serverText(`${text}. Löscht endgültig: rm x`)).toBe(`${said}. Deletes permanently: rm x`);
      expect(english.serverText(`${text}. Ich mach das gleich.`)).toBe(`${text}. Ich mach das gleich.`);
    }
    expect(ways()).toContain('{}. Das läuft ohne den Schutz von OrbitBot und kann an alle deine Daten: {}');
    expect(english.serverText('Steuert Musik und TextEdit auf deinem Mac')).toBe('Controls Music and TextEdit on your Mac');
  });

  it('and the apps they name', () => {
    const apps = [...ways().split('const APPS:')[1].split('];')[0].matchAll(/\("([^"]+)", "([^"]+)"\)/g)].map(match => [match[1], match[2]]);
    expect(apps.length).toBeGreaterThan(20);
    for (const german of new Set(apps.map(([, name]) => name))) {
      const app = english.serverText(`Steuert ${german} auf deinem Mac`).match(/^Controls (.+) on your Mac$/)[1];
      const names = apps.filter(([, name]) => name === german).map(([name]) => name);
      expect(names, german).toContain(app.toLowerCase());
      if (names.length > 1) expect(app, german).not.toBe(german);
    }
  });

  it('those for a change in the app too', () => {
    const bridge = Object.values(import.meta.glob('../../../crates/server/src/app_bridge.rs', { query: '?raw', import: 'default', eager: true }))[0];
    const titles = [...new Set([...bridge.matchAll(/Card\(\w+, "([^"]+)"\)/g)].map(match => match[1]))];
    expect(titles.length).toBeGreaterThan(20);
    expect(titles.filter(title => english.serverText(title) === title)).toEqual([]);
  });

  it('what sends a message without a named button, also with the purpose behind it', () => {
    const line = what => `Sendet oder postet in deinem Namen: ${what}`;
    expect(english.serverText(line('Eingabe bestätigen'))).toBe('Sends or posts in your name: Confirm the input');
    expect(english.serverText(line('Text mit Zeilenumbruch (Reply to Anna)'))).toBe('Sends or posts in your name: Text with a line break (Reply to Anna)');
    expect(english.serverText(line('Tastenkürzel zum Senden (Reply to Anna)'))).toBe('Sends or posts in your name: Keyboard shortcut for sending (Reply to Anna)');
    // A button's own name and other text stay as they are.
    expect(english.serverText(line('„Eingabe bestätigen“ (Reply)'))).toBe('Sends or posts in your name: „Eingabe bestätigen“ (Reply)');
    expect(english.serverText('Sendet in deinem Namen: Eingabe bestätigen')).toBe('Sends in your name: Eingabe bestätigen');
    expect(german.serverText(line('Eingabe bestätigen (Antwort)'))).toBe(line('Eingabe bestätigen (Antwort)'));
  });

  it('the lines the server adds: an old version that cannot be kept, sending after private data', () => {
    expect(english.serverText('Überschreibt eine vorhandene Datei: cp a b Die alte Fassung lässt sich nicht vorher sichern.')).toBe('Overwrites an existing file: cp a b The old version cannot be saved first.');
    expect(english.serverText('Schickt nach dem Lesen privater Daten etwas an fremd.example')).toBe('Sends something to fremd.example after reading private data');
  });

  it('keep whom it goes to', () => {
    expect(english.serverText('Sendet eine Nachricht in deinem Namen an a@b.de')).toBe('Sends a message in your name to a@b.de');
    expect(english.serverText('Liest private Daten (Kontakte, Fotos): sqlite3 x')).toBe('Reads private data (contacts, photos): sqlite3 x');
    // Every kind of login details has an English name (crates/approvals/src/private/logins.rs).
    const logins = Object.values(import.meta.glob('../../../crates/approvals/src/private/logins.rs', { query: '?raw', import: 'default', eager: true }))[0];
    const labels = [...logins.matchAll(/kind\(\s*"\w+",\s*"([^"]+)"/g)].map(match => match[1]);
    expect(labels).toHaveLength(4);
    for (const label of labels) expect(english.serverText(`Liest Zugangsdaten auf deinem Mac (${label}): cat x`)).not.toContain(label);
    expect(english.serverText('Schickt Zugangsdaten (shop/.env) an 172.17.0.1:18620')).toBe('Sends login details (shop/.env) to 172.17.0.1:18620');
    expect(english.serverText('Schickt Zugangsdaten von deinem Mac (SSH-Schlüssel) an einen anderen Rechner')).toBe('Sends login details from your Mac (SSH keys) to another computer');
    expect(english.serverText('Schickt private Daten von deinem Mac (Kontakte) an fremd.example')).toBe('Sends private data from your Mac (contacts) to fremd.example');
    // Cards of an older version.
    expect(english.serverText('Schickt Zugangsdaten von deinem Mac (.env-Datei) an einen anderen Rechner: scp x')).toBe('Sends login details from your Mac (.env file) to another computer: scp x');
    expect(english.serverText('Schickt private Daten von deinem Mac (Kontakte) an einen anderen Rechner: scp x')).toBe('Sends private data from your Mac (contacts) to another computer: scp x');
    expect(english.serverText('Liest Zugangsdaten auf deinem Mac (SSH-Schlüssel, .env-Datei): cat x')).toBe('Reads login details on your Mac (SSH keys, .env file): cat x');
  });
});

describe('the status lines of a payment', () => {
  const shop = import.meta.glob('../../../crates/server/src/shop/pay_{b,c,own}.rs', { query: '?raw', import: 'default', eager: true });
  const code = Object.values(shop).map(raw => raw.split('mod tests {')[0].replace(/\\\n\s*/g, '')).join('\n');
  const literals = (pattern, keep = () => true) => [...new Set([...code.matchAll(pattern)].flatMap(call => [...call[1].matchAll(/"([^"]+)"/g)].map(match => match[1])).filter(keep))];
  const filled = line => line.replace('statt {}', 'statt 20,00 €').replace('verlangt {}', 'verlangt 25,00 €').replace('Gekauft für {}', 'Gekauft für 12,90 €').replace('{why}', 'Die Kasse hat sich geändert.').replace(/\{\w*\}/g, 'shop.example');
  const isGerman = line => /[äöüß]|\b(?:Kasse|Bezahl|Karte|Shop fragt|nicht|bitte)\b/i.test(line);
  const sentence = line => / /.test(line) && /^[A-ZÄÖÜ{]/.test(line);
  const reasons = () => [...literals(/(?:on_screen|to_screen|fall_back|Before::Screen)\(([\s\S]*?)\)[;,)]/g, line => /^[A-ZÄÖÜ].* .*\.$/.test(line)), ...literals(/fn from_vault\(([\s\S]*?)\n {4}\}/g, line => /\.$/.test(line))].map(filled);

  it('say why the user pays, in English', () => {
    expect(reasons().length).toBeGreaterThan(22);
    for (const reason of reasons()) {
      for (const line of [`${reason} Bezahl bitte selbst auf dem Bildschirm.`, `Der Kauf bei shop.example läuft nicht allein: ${reason} Du bekommst eine neue Bezahlkarte.`]) {
        expect(isGerman(english.serverText(line)), english.serverText(line)).toBe(false);
        expect(german.serverText(line)).toBe(line);
      }
    }
    expect(english.serverText('Der Kauf bei shop.example läuft nicht allein: Die Kasse verlangt 25,00 € statt 20,00 €. Du bekommst eine neue Bezahlkarte.')).toBe('The purchase at shop.example does not run by itself: The checkout asks for 25,00 € instead of 20,00 €. You get a new pay card.');
  });

  it('and every other title and text', () => {
    const lines = literals(/\bline\(\n([\s\S]*?)\n\s*\);/g, sentence).map(filled);
    expect(lines.length).toBeGreaterThan(12);
    expect(lines.filter(line => isGerman(english.serverText(line)))).toEqual([]);
    expect(english.serverText('shop.example, Bestellung Nr. A-17')).toBe('shop.example, order no. A-17');
    expect(english.serverText('Neue Schuhe: Jetzt 12,90 €')).toBe('Neue Schuhe: now 12,90 €');
    expect(english.serverText('Neue Schuhe: Wieder da')).toBe('Neue Schuhe: back in stock');
  });
});

describe('the status lines of a price watch', () => {
  const watch = Object.values(import.meta.glob('../../../crates/server/src/shop/watch.rs', { query: '?raw', import: 'default', eager: true }))[0];
  const code = withoutTests(watch).replace(/\\\n\s*/g, '');
  const titles = () => {
    const [block] = code.match(/let \(title, what\) = match [\s\S]*?\n\s*\};/);
    return [...new Set([
      ...[...block.matchAll(/"([^"{}]+)",\s*(?:format!|"[^"]+"\s*\.into)/g)].map(match => match[1]),
      ...[...code.matchAll(/status_line\(\s*app,\s*[\w.&]+,\s*"([^"]+)"/g)].map(match => match[1]),
    ])];
  };

  it('have every title in English', () => {
    expect(titles()).toEqual(expect.arrayContaining(['Seite gesperrt', 'Seite nicht erreichbar', 'Seite nicht lesbar', 'Beobachtung läuft', 'Treffer']));
    expect(titles().filter(title => english.serverText(title) === title)).toEqual([]);
    for (const title of titles()) expect(german.serverText(title)).toBe(title);
  });

  it('say in English why no hint comes', () => {
    const texts = [...code.matchAll(/"((?:Der Shop|Zweimal|\{\}: Der Server)[^"]+)"/g)].map(match => match[1]);
    expect(texts).toHaveLength(4);
    const lines = texts.map(text => (text.startsWith('{}') ? text.replace('{}', 'Kopfhörer') : `Kopfhörer: ${text}`).replace('{status}', text.startsWith('Zweimal') ? '503.' : '403'));
    for (const line of lines) {
      expect(english.serverText(line), line).not.toBe(line);
      expect(german.serverText(line)).toBe(line);
    }
    expect(english.serverText('Kopfhörer: Der Shop lässt die Abfrage nicht zu (403). So kommt kein Hinweis.')).toBe('Kopfhörer: The shop does not allow the check (403). You will get no hint this way.');
    expect(english.serverText('Kopfhörer: Zweimal antwortete die Seite mit Fehler 503. Der Server versucht es alle 6 Stunden weiter.')).toBe('Kopfhörer: The page answered with error 503 twice. The server keeps trying every 6 hours.');
  });
});

describe('the card that asks for the 1Password key', () => {
  it('has its title in English', () => {
    const rust = Object.values(import.meta.glob('../../../crates/server/src/onepassword.rs', { query: '?raw', import: 'default', eager: true }))[0];
    const [, label] = rust.match(/"secretName":TOKEN_SECRET, "label":"([^"]+)"/);
    expect(english.serverText(label)).toBe('Key of the 1Password service account');
    expect(german.serverText(label)).toBe(label);
    // The card and its dialog take their title from secureMeta: it has to ask for the translation.
    const chat = Object.values(import.meta.glob('../../../crates/server/assets/chat.js', { query: '?raw', import: 'default', eager: true }))[0];
    const meta = chat.split('function secureMeta(')[1].split('function secureFieldsHtml(')[0];
    expect(meta).toContain('title: serverText(card.label) || name');
  });
});

describe('single server lines a person acts on', () => {
  it('the warning about a sign-in page that does not belong to the 1Password item', () => {
    const warning = own => `Achtung: Der Eintrag „GitHub“ ${own}, die Seite ist aber githud.com. Trotzdem mit dem Login aus 1Password anmelden?`;
    expect(english.serverText(warning('gehört zu github.com'))).toBe('Warning: The item “GitHub” belongs to github.com, but the page is githud.com. Sign in with the login from 1Password anyway?');
    expect(english.serverText(warning('gehört zu github.com, gist.github.com'))).toContain('belongs to github.com, gist.github.com, but the page is githud.com.');
    expect(english.serverText(warning('hat in 1Password keine Website'))).toBe('Warning: The item “GitHub” has no website in 1Password, and the page is githud.com. Sign in with the login from 1Password anyway?');
    const rust = Object.values(import.meta.glob('../../../crates/server/src/onepassword.rs', { query: '?raw', import: 'default', eager: true }))[0];
    expect(rust).toContain('Achtung: Der Eintrag „{}“ {own}, die Seite ist aber {domain}. Trotzdem mit dem Login aus 1Password anmelden?');
  });

  it('the pair page says in English why a handoff ended without an answer', () => {
    const rust = Object.values(import.meta.glob('../../../crates/server/src/chat/handoff.rs', { query: '?raw', import: 'default', eager: true }))[0];
    const reasons = [...withoutTests(rust).matchAll(/format!\("\{to_name\} ([^"]+)"\)/g)].map(m => `Research Buddy ${m[1]}`).concat('Research Buddy wurde gelöscht.');
    expect(reasons.map(english.serverText)).toEqual(['Research Buddy answered without text.', 'Research Buddy failed.', 'Research Buddy was stopped.', 'Research Buddy did not answer in time.', 'Research Buddy was deleted.']);
    const html = englishPair.pairHtml([{ id: 1, fromBot: 'a', toBot: 'b', brief: 'x', reply: null, state: 'quiet', reason: 'Mira hat ohne Text geantwortet.', createdAt: 0, finishedAt: 1, notes: [], approval: null }], { nameOf: () => 'Mira' });
    expect(html).toContain('Mira answered without text.');
  });

  it('why some mails of a full routine are not handled', () => {
    const rust = Object.values(import.meta.glob('../../../crates/server/src/mail/ingest.rs', { query: '?raw', import: 'default', eager: true }))[0];
    const [, title, text] = withoutTests(rust).match(/"cap",\s*"([^"]+)",\s*format!\("([^"]+)"\)/);
    expect(english.serverText(title)).toBe('Emails skipped');
    expect(english.serverText(text.replace('{name}', 'Receipts'))).toBe('Receipts: Too many emails at once. Some will not be handled.');
    // lines an older version already wrote into the chat
    expect(english.serverText('Receipts: zu viele Mails auf einmal, einige warten nicht.')).toBe('Receipts: Too many emails at once. Some will not be handled.');
  });

  it('why a mail to oneself starts no routine', () => {
    const rust = Object.values(import.meta.glob('../../../crates/server/src/mail/ingest.rs', { query: '?raw', import: 'default', eager: true }))[0];
    const [, title, text] = withoutTests(rust).match(/"own",\s*"([^"]+)",\s*format!\("([^"]+)"\)/);
    expect(english.serverText(title)).toBe('Skipped your own email');
    expect(english.serverText(text.replace('{name}', 'Receipts'))).toBe('Receipts: emails from yourself do not count, test from another address.');
  });
});

describe('setup progress of a new server', () => {
  // share/deploy/install-server.sh writes these German lines into the progress file that the English onboarding shows.
  const script = import.meta.glob('../../../share/deploy/install-server.sh', { query: '?raw', import: 'default', eager: true });
  const lines = () => {
    const raw = Object.values(script)[0];
    const found = new Set();
    for (const match of raw.matchAll(/(?:text|error)='([^']+)'/g)) found.add(match[1]);
    for (const [line] of raw.matchAll(/^\s*report .*/gm)) for (const match of line.matchAll(/'([A-ZÄÖÜ][^']+)'/g)) found.add(match[1]);
    return [...found].filter(line => line !== 'Fertig'); // the last line is never shown: the wizard moves on
  };
  it('translates every fixed line', () => {
    expect(lines().length).toBeGreaterThan(9);
    expect(lines().filter(line => english.serverText(line) === line)).toEqual([]);
  });
});
