import { describe, expect, it } from 'vitest';
import { readableDetail } from '../../../crates/server/assets/core/approval-text.js';
import { detectLanguage, serverText, speak, t } from '../../../crates/server/assets/core/i18n.js';

// The fixed words on a card follow the language the user wrote in, not the app's (first live user test).
describe('the language of a card', () => {
  it('reads it from what the user wrote, and leaves it open when that does not tell', () => {
    expect(detectLanguage('book me a table for 2 tonight')).toBe('en');
    expect(detectLanguage('reservier mir heute Abend einen Tisch für 2')).toBe('de');
    for (const text of ['ok', '2', '', undefined]) expect(detectLanguage(text)).toBe(null);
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
});
