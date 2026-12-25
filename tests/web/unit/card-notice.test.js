import { describe, expect, it } from 'vitest';
import { speak } from '../../../crates/server/assets/core/i18n.js';
import { cardNoticeBody } from '../../../crates/server/assets/core/mission-notice.js';

describe('cardNoticeBody', () => {
  it('an overwrite card never announces "Endgültig löschen"', () => {
    const card = { kind: 'approval', reason: 'loeschen', label: 'Endgültig löschen', overwrite: true, text: 'Überschreibt eine vorhandene Datei: ~/a.txt' };
    expect(cardNoticeBody(card)).toBe('Überschreibt eine vorhandene Datei: ~/a.txt');
    expect(cardNoticeBody({ ...card, text: '' })).not.toContain('löschen');
  });

  it('other open tiles keep their question, label or reason', () => {
    expect(cardNoticeBody({ kind: 'question', question: 'Welche Farbe?' })).toBe('Welche Farbe?');
    expect(cardNoticeBody({ kind: 'approval', reason: 'loeschen', label: 'Endgültig löschen' })).toBe('Endgültig löschen');
    expect(cardNoticeBody({ kind: 'approval', reason: 'geld' })).toBe('geld');
    expect(cardNoticeBody({ kind: 'draft' })).toMatch(/Antwort|answer/);
  });

  it('says in English what every kind of approval is about, and the server\'s own request', () => {
    const rust = import.meta.glob('../../../crates/approvals/src/lib.rs', { query: '?raw', import: 'default', eager: true });
    const labels = [...Object.values(rust)[0].split('fn label_de')[1].split('fn parse')[0].matchAll(/=> "([^"]+)"/g)].map(match => match[1]);
    expect(labels).toHaveLength(9);
    speak('en');
    try {
      for (const label of labels) expect(cardNoticeBody({ kind: 'approval', reason: 'x', label })).not.toContain(label);
      expect(cardNoticeBody({ kind: 'approval', reason: 'geld', label: 'Geld ausgeben' })).toBe('Spend money');
      expect(cardNoticeBody({ kind: 'handoff', question: 'Bezahl auf dem Live-Bildschirm. Prüf: Gesamt 12,90 € bei shop.example. Tipp danach auf Erledigt.' })).toBe('Pay on the live screen. Check: total 12,90 € at shop.example. Then tap Done.');
      expect(cardNoticeBody({ kind: 'handoff', question: 'Deine Bank wartet noch auf dich: Bestätige die Zahlung auf dem Live-Bildschirm oder in deiner Banking-App. Gesamt 12,90 € bei shop.example. Tipp danach auf Erledigt.' })).toBe('Your bank is still waiting for you: confirm the payment on the live screen or in your banking app. Total 12,90 € at shop.example. Then tap Done.');
    } finally { speak(null); }
  });
});
