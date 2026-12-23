import { describe, expect, it } from 'vitest';
import { openProducts } from '../../../crates/server/assets/core/product-window.js';
import tokens from '../../../crates/server/assets/core/tokens.css?raw';
import shared from '../../../apps/macos/ui/shared.css?raw';

describe('final review of 0.5.9', () => {
  it('the saving comes back with the first shop of the product window', () => {
    const offers = [{ shop: 'A', price: '69 €' }, { shop: 'B', price: '79 €' }];
    const none = () => {};
    openProducts({
      card: { items: [{ name: 'Lampe', price: '69 €', was: '99 €', offers }] }, first: 0, host: document.body, chat: { type: 'bot', id: 'x' },
      look: () => ({ saving: '<em class="save">−31 %</em>', badge: '', mark: '' }), tile: () => null, reveal: none, add: none, buy: none, cart: none,
    });
    const price = () => document.querySelector('.pw-price').textContent;
    expect(price()).toContain('31');
    document.querySelector('[data-offer="1"]').click();
    expect(price()).not.toContain('31');
    document.querySelector('[data-offer="0"]').click();
    expect(price()).toContain('31');
  });

  it('the dark colours of the Mac windows are those of the app', () => {
    const dark = css => css.split(':root[data-theme="light"]')[0];
    const values = css => new Map([...dark(css).matchAll(/^\s*(--[a-z-]+):\s*([^;]+);/gm)].map(match => [match[1], match[2]]));
    const app = values(tokens);
    for (const [name, value] of values(shared)) if (app.has(name)) expect(value, name).toBe(app.get(name));
  });
});
