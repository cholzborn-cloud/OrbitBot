import { describe, expect, it } from 'vitest';
import { cardNoticeBody, waitsForUser } from '../../../crates/server/assets/core/mission-notice.js';

describe('a card that waits for the user', () => {
  it('a pay card and a connect card notify like the others', () => {
    const pay = { kind: 'payCard', status: 'pending', shop: 'Laden', total: '12,00 €' };
    expect(waitsForUser(pay)).toBe(true);
    expect(cardNoticeBody(pay)).toBe('Bezahlen bei Laden: 12,00 €');
    expect(waitsForUser({ kind: 'connect', status: 'pending', plugin: 'gmail' })).toBe(true);
    expect(cardNoticeBody({ kind: 'connect', status: 'pending', plugin: 'gmail' })).toBe('Ein Konto muss verbunden werden');
  });
  it('one that is decided or on its way does not', () => {
    expect(waitsForUser({ kind: 'payCard', status: 'paying' })).toBe(false);
    expect(waitsForUser({ kind: 'connect', status: 'connected' })).toBe(false);
    expect(waitsForUser({ kind: 'question', picked: 0 })).toBe(false);
    expect(waitsForUser({ kind: 'question' })).toBe(true);
    expect(waitsForUser(undefined)).toBe(false);
    // The "how do we go on" card never notifies nor marks the Orbi as waiting.
    expect(waitsForUser({ kind: 'question', next: true })).toBe(false);
  });
});

