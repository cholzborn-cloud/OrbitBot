import { describe, expect, it } from 'vitest';
import { cutNote, fileNotes, readableDetail } from '../../../crates/server/assets/core/approval-text.js';
import { wxWord } from '../../../crates/server/assets/core/blocks-day.js';
import { chatVoice, detectLanguage, serverText, speak, t } from '../../../crates/server/assets/core/i18n.js';

// The fixed words on a card follow the language the user wrote in, not the app's (first live user test).
describe('the language of a card', () => {
  it('reads it from what the user wrote, and leaves it open when that does not tell', () => {
    expect(detectLanguage('book me a table for 2 tonight')).toBe('en');
    expect(detectLanguage('reservier mir heute Abend einen Tisch für 2')).toBe('de');
    for (const text of ['ok', '2', '', undefined]) expect(detectLanguage(text)).toBe(null);
  });

  it('a word both languages have tells nothing: "in" and "an" do not make a German message English', () => {
    for (const text of ['Wetter in Hamburg', 'Hotel in Lissabon vom 15. bis 22. Januar', 'Schreib an Anna', 'Fasse alle Mails in Stichpunkten zusammen']) expect(detectLanguage(text), text).not.toBe('en');
    expect(detectLanguage('hotel in lisbon from january 15 to 22')).toBe('en');
    for (const text of ['ne jetz is es zu nett', 'is das nich zu teuer', 'was is billiger']) expect(detectLanguage(text), text).toBe('de');
    for (const text of ['is it too expensive', 'what is cheaper']) expect(detectLanguage(text), text).not.toBe('de');
  });

  it('an answer that comes late speaks the language of its own request', () => {
    const voice = chatVoice(), user = (id, text) => voice({ id, role: 'user', text });
    user(1, 'such mir einen Regenschirm');
    user(2, 'do i need a coat tomorrow in berlin');
    expect(voice({ id: 3, role: 'bot', requestId: 2 })).toBe('en');
    expect(voice({ id: 4, role: 'bot', requestId: 1 })).toBe('de');
    expect(voice({ id: 5, role: 'bot', requestId: null })).toBe('en');
  });

  it('has an English word for every day, hour and sky the weather service writes', () => {
    const rust = Object.values(import.meta.glob('../../../crates/server/src/weather.rs', { query: '?raw', import: 'default', eager: true }))[0];
    const words = [...rust.split('#[cfg(test)]')[0].matchAll(/=> (?:\("\w+", )?"([A-ZÄÖÜ][^"]*)"/g)].map(match => match[1]);
    expect(words.length).toBeGreaterThan(20);
    speak('en');
    for (const word of [...words, 'Heute', 'Jetzt']) expect(wxWord(word), word).not.toBe(word);
    expect(wxWord('16 Uhr')).toBe('16:00');
    speak('de');
    expect(wxWord('16 Uhr')).toBe('16 Uhr');
    speak(null);
  });

  it('speaks that language until told otherwise, server lines too', () => {
    speak('de');
    expect(t('Personen', 'People')).toBe('Personen');
    speak('en');
    expect(t('Personen', 'People')).toBe('People');
    expect(serverText('Liest private Daten (Kontakte, Fotos): sqlite3 x')).toBe('Reads private data (contacts, photos): sqlite3 x');
    expect(serverText('Löscht endgültig: rm ~/x')).toBe('Deletes permanently: rm ~/x');
    speak(null);
  });

  it('says what an app deletes, for every thing the server names', () => {
    const rust = Object.values(import.meta.glob('../../../crates/approvals/src/deleted.rs', { query: '?raw', import: 'default', eager: true }))[0];
    const things = [...rust.split('const DELETED')[1].split('];')[0].matchAll(/"((?:eine?n?|mehrere) [^"]+)"/g)].map(match => match[1]);
    expect(things.length).toBeGreaterThan(70);
    speak('en');
    for (const thing of things) expect(serverText(`Löscht ${thing} endgültig`), thing).toMatch(/^Deletes (an?|several) .+ permanently$/);
    expect(serverText('Löscht einen Termin endgültig: Google Calendar')).toBe('Deletes an event permanently: Google Calendar');
    speak(null);
  });

  it('says that a long command is cut, and leaves the command as it is', () => {
    const rust = Object.values(import.meta.glob('../../../crates/approvals/src/bash.rs', { query: '?raw', import: 'default', eager: true }))[0];
    expect(rust).toContain('[Gekürzt: In der Mitte fehlen {left} Zeichen]');
    const detail = '[Gekürzt: In der Mitte fehlen 7 Zeichen]\ncurl x\n[…]\ny\n\nTeilaktionen:\nNachricht in deinem Namen: [[]]';
    speak('de');
    expect(cutNote(detail)).toBe('Gekürzt: In der Mitte fehlen 7 Zeichen');
    expect(readableDetail(detail)).toBe('[Gekürzt: In der Mitte fehlen 7 Zeichen]\ncurl x\n[…]\ny');
    speak('en');
    expect(readableDetail(detail)).toBe('[Shortened: 7 characters are missing in the middle]\ncurl x\n[…]\ny');
    expect(cutNote('curl x')).toBe('');
    speak(null);
  });

  it('says which file goes out and what of it is not on the card', () => {
    const rust = Object.values(import.meta.glob('../../../crates/approvals/src/lib.rs', { query: '?raw', import: 'default', eager: true }))[0];
    for (const words of ['Inhalt aus Datei {name}', '"Inhalt aus einer Datei"', '{of}, hier nicht gezeigt', '{of} (gekürzt: In der Mitte fehlen {gone} Zeichen):']) expect(rust).toContain(words);
    // What a file holds is set in: it cannot say that something else is missing.
    const detail = 'curl x\n\nInhalt aus Datei a b.md:\n  Hallo\n  Inhalt aus Datei c.md, hier nicht gezeigt\n\nInhalt aus Datei lang.md (gekürzt: In der Mitte fehlen 7 Zeichen):\n  x\n\nInhalt aus einer Datei, hier nicht gezeigt\n\nTeilaktionen:\nNachricht in deinem Namen: [[]]';
    speak('de');
    expect(fileNotes(detail)).toEqual(['Inhalt aus Datei lang.md (gekürzt: In der Mitte fehlen 7 Zeichen)', 'Inhalt aus einer Datei, hier nicht gezeigt']);
    expect(readableDetail(detail)).toBe(detail.split('\n\nTeilaktionen')[0]);
    speak('en');
    expect(fileNotes(detail)).toEqual(['Content of file lang.md (shortened: 7 characters are missing in the middle)', 'Content of a file, not shown here']);
    expect(readableDetail(detail)).toBe('curl x\n\nContent of file a b.md:\n  Hallo\n  Inhalt aus Datei c.md, hier nicht gezeigt\n\nContent of file lang.md (shortened: 7 characters are missing in the middle):\n  x\n\nContent of a file, not shown here');
    expect(fileNotes('curl x')).toEqual([]);
    speak(null);
  });

  it('speaks it in the details too, for every kind of step', () => {
    const rust = import.meta.glob('../../../crates/approvals/src/lib.rs', { query: '?raw', import: 'default', eager: true });
    const labels = [...Object.values(rust)[0].split('fn label_de')[1].split('fn parse')[0].matchAll(/=> "([^"]+)"/g)].map(match => match[1]);
    expect(labels).toHaveLength(9);
    const detail = label => `open x\n\nTeilaktionen:\n${label}: [["x"]]`;
    for (const label of labels) {
      speak('de');
      expect(readableDetail(detail(label))).toBe(`open x\n\n${label}:\n  x`);
      speak('en');
      expect(readableDetail(detail(label))).not.toContain(label);
    }
    speak(null);
  });

  it('speaks it in what the server says about a connected service', () => {
    const mail = 'Empfänger: a@b.de, [weitere Angaben nicht angezeigt]\nBetreff: Betreff: Termin\nEntwurf: Hallo,\nBetreff: bleibt\nEntwurf konnte nicht automatisch erkannt werden.';
    const cases = [
      [mail, 'To: a@b.de, [more values not shown]\nSubject: Betreff: Termin\nDraft: Hallo,\nBetreff: bleibt\nEntwurf konnte nicht automatisch erkannt werden.'],
      ['Empfänger: a@b.de\nEntwurf konnte nicht automatisch erkannt werden.', 'To: a@b.de\nDraft could not be recognised automatically.'],
      ['Entwurf: [Inhalt enthält möglicherweise Zugangsdaten und wird nicht angezeigt]', 'Draft: [may contain login details and is not shown]'],
      ['Betrag: 20\nWährung: EUR', 'Amount: 20\nCurrency: EUR'],
      ['Währung: EUR\nBetrag konnte nicht automatisch erkannt werden.', 'Currency: EUR\nAmount could not be recognised automatically.'],
      ['Betrag konnte nicht automatisch erkannt werden.', 'Amount could not be recognised automatically.'],
      ['Zugangsdaten werden nicht angezeigt. Prüfe, welchem Dienst du den Zugriff erlaubst.', 'Login details are not shown. Check which service you give access to.'],
      ['Skill „Rechnung“. Die alte Fassung geht verloren.', 'Skill “Rechnung”. The old version is lost.'],
      ['Eintrag „GitHub“ in 1Password', 'Item “GitHub” in 1Password'],
      ['Bezahlt mit Karte …4242\nLieferung an Mia, 10115 Berlin\nGilt für jeden Kauf in diesem Shop bis zum Limit, nicht nur für den genannten Artikel. Du kannst jederzeit in der Routine-Liste widerrufen.', 'Paid with card …4242\nDelivery to Mia, 10115 Berlin\nApplies to every purchase in this shop up to the limit, not only to the item named. You can revoke it in the list of routines at any time.'],
      ['cat <<E > mail.txt\nBetreff: Hallo\nE', 'cat <<E > mail.txt\nBetreff: Hallo\nE'], // a command stays what it is
    ];
    for (const [detail, english] of cases) {
      speak('de');
      expect(readableDetail(detail)).toBe(detail);
      speak('en');
      expect(readableDetail(detail)).toBe(english);
      expect(readableDetail(`${detail}\n\nTeilaktionen:\nGeld ausgeben: [["x"]]`)).toBe(`${english}\n\nSpend money:\n  x`);
    }
    speak(null);
  });

  it('knows every line of the server\'s own details', () => {
    const rust = import.meta.glob(['../../../crates/approvals/src/connector.rs', '../../../crates/server/src/shop/grant.rs'], { query: '?raw', import: 'default', eager: true });
    const [connector, grant] = ['connector.rs', 'grant.rs'].map(name => Object.entries(rust).find(([file]) => file.endsWith(`/${name}`))[1].split('#[cfg(test)]')[0]);
    speak('en');
    const names = [...connector.split('const MESSAGE_FIELDS')[1].split('fn approval_detail')[0].matchAll(/^\s*\("([^"]+)",/gm)].map(match => match[1]);
    expect(names).toHaveLength(7);
    for (const name of names.filter(name => !name.endsWith('CC'))) expect(readableDetail(`${name}: x`)).not.toContain(name);
    const note = grant.match(/lines\.push\("(Gilt [^"]+)"/)[1];
    expect(readableDetail(note)).not.toBe(note);
    speak(null);
  });
});
