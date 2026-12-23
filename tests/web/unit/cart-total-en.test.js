// The cart's total is written like the prices above it, in the UI language; the server's `total` is for the Orbi.
import { beforeAll, describe, expect, it } from 'vitest';
import { inEnglish } from './language.js';

let blocks;
let cart;
beforeAll(async () => {
  await inEnglish(async () => {
    blocks = await import('../../../crates/server/assets/core/blocks.js');
    cart = await import('../../../crates/server/assets/core/cart.js');
  });
});

const url = 'https://www.otto.de/p/1';
const card = { kind: 'block', v: 1, rev: 1, type: 'products', items: [{ name: 'Kabel', shop: 'Otto', price: '12,90 €', url }] };

describe('cart total in English', () => {
  it('matches the rows', () => {
    document.body.innerHTML = `<div id="feed">${blocks.blockHtml({ id: 1, role: 'bot', card })}</div>`;
    const feed = document.getElementById('feed');
    blocks.wire(feed, () => card, async () => true); blocks.hydrate(feed, () => card);
    cart.setCart('', { items: [{ id: '1', name: 'Kabel', shop: 'Otto', url, qty: 1, unitCents: 1290, currency: 'EUR' }], total: '12,90 €' });
    feed.querySelector('[data-add="0"]').click();
    expect(document.querySelector('.cart-page [data-total]').textContent).toBe('€12.90');
  });
});
