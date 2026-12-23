import { describe, expect, it } from 'vitest';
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
});
