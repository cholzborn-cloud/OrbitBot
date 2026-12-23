import { beforeAll, describe, expect, it, vi } from 'vitest';
import { inEnglish } from './language.js';

// In English the fixed German lines the server writes itself (runner.rs and its child modules, group.rs, status.rs, auth.rs, vault.rs) show in English.
// The tests read the Rust sources, so a new fixed line that is not translated fails here.
const sources = import.meta.glob('../../../crates/server/src/{runner,approval_cards,delegation,group_run,group,status,auth,vault,memory_summary}.rs', { query: '?raw', import: 'default', eager: true });
const rust = name => Object.entries(sources).find(([file]) => file.endsWith(`/${name}.rs`))[1];
const withoutTests = raw => raw.split('#[cfg(test)]')[0];
const RUNNER = ['runner', 'approval_cards', 'delegation', 'group_run']; // runner.rs and the child modules that hold parts of it
const sample = text => text.replace(/\{when\}/g, 'um 10:00').replace(/\{mins\}/g, '5').replace(/\{\w*\}/g, 'x');
const GERMAN = /[äöüß]|\b(der|die|das|nicht|ist|und|ein|eine|dich|dir|deine|deinen|einen|einem|einer|im|an)\b/i;

let english;
let german;
let englishError;
beforeAll(async () => {
  vi.resetModules();
  await inEnglish(async () => {
    english = await import('../../../crates/server/assets/core/i18n.js');
    englishError = (await import('../../../crates/server/assets/core/ui.js')).germanError;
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
    expect(english.serverText('Ich bin gerade abgemeldet. Melde mich unter Einstellungen → Programme kurz neu an.')).toBe('I am signed out right now. Sign me in again briefly under Settings → Programs.');
    expect(english.serverText('Gmail ist nicht mehr angemeldet. Melde dich unter Einstellungen → Programme neu an.')).toBe('Gmail is signed out. Sign in again under Settings → Programs.');
  });

  it('translates the lines of delegations, the mailbox card, the login card and the summary', () => {
    expect(english.serverText('Ava war zu lange dran und hat aufgehört.')).toBe('Ava took too long and stopped.');
    expect(english.serverText('Ava ist nicht weitergekommen: Fehler')).toBe('Ava did not get any further: Fehler');
    expect(english.serverText('Ava wurde pausiert, bevor die Aufgabe fertig war.')).toBe('Ava was paused before the task was done.');
    expect(english.serverText('Dein Login für Gmail auf mail.google.com eintragen?')).toBe('Enter your login for Gmail on mail.google.com?');
    expect(english.serverText('Dein Login auf example.com eintragen?')).toBe('Enter your login for example.com?');
    expect(english.serverText('Die Zusammenfassung ist fehlgeschlagen: kaputt')).toBe('The summary failed: kaputt');
    expect(english.serverText('Für „Büro“ ist nichts gespeichert.')).toBe('Nothing is saved for “Büro”.');
    expect(english.serverText('Postfach pausiert')).toBe('Mailbox paused');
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
  // Not a sentence on a card: why a step runs only alone (for the Orbi), and a hint below hidden values.
  const ELSEWHERE = ['OrbitBot bedient nur der Nutzer', 'Dialog des Systems', 'Feld für Passwort, Code oder Karte', 'Return kann senden oder bestätigen', 'Zugangsdaten werden nicht angezeigt. Prüfe, welchem Dienst du den Zugriff erlaubst.'];
  const cards = () => [...new Set(code.flatMap(([, raw]) => [...raw.matchAll(/"([A-ZÄÖÜ][^"\\\n]* [^"\\\n]*)"/g)].map(match => match[1])))]
    .filter(line => (GERMAN.test(line) || /^\S+t /.test(line)) && !ELSEWHERE.includes(line) && !line.startsWith('Das läuft ohne'))
    .map(line => line.replace('Liest private Daten ({}){}{how}', 'Liest private Daten (Kontakte): x').replace('{name}“ {text}', 'x“ löscht').replace('{}. Das', 'Öffnet etwas auf deinem Mac. Das').replace(/\{\w*\}/g, 'x'));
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

  it('keep whom it goes to', () => {
    expect(english.serverText('Sendet eine Nachricht in deinem Namen an a@b.de')).toBe('Sends a message in your name to a@b.de');
    expect(english.serverText('Liest private Daten (Kontakte, Fotos): sqlite3 x')).toBe('Reads private data (contacts, photos): sqlite3 x');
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
