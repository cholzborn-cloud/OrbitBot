// The order card's status in English: the server sends its German text plus the state name (`state`).
import { beforeAll, describe, expect, it } from 'vitest';
import { inEnglish } from './language.js';

let mod;
beforeAll(async () => {
  mod = await inEnglish(() => import('../../../crates/server/assets/core/blocks-shop.js'));
});

describe('order card status in English', () => {
  it('shows a known state in English', () => {
    expect(mod.orderStatus({ status: 'Bestellt, wird verpackt', state: 'paid' })).toBe('Ordered, being packed');
    expect(mod.orderStatus({ status: 'Preis geändert, neue Karte', state: 'price_changed' })).toBe('Price changed, new card');
    expect(mod.orderStatus({ status: 'Wird bezahlt', state: 'container_paying' })).toBe('Paying');
  });

  it('keeps the stored text of an older card or an unknown state', () => {
    expect(mod.orderStatus({ status: 'Bestellt, wird verpackt' })).toBe('Bestellt, wird verpackt');
    expect(mod.orderStatus({ status: 'Etwas Neues', state: 'toString' })).toBe('Etwas Neues');
  });
});
