import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { blockHtml, forgetViews, hydrate, shopOf, wire } from '../../../crates/server/assets/core/blocks.js';
import { productBadges } from '../../../crates/server/assets/core/blocks-shop.js';
import { setCart } from '../../../crates/server/assets/core/cart.js';
import { gallery, wireGallery } from '../../../crates/server/assets/core/gallery.js';
import { measure } from '../../../crates/server/assets/core/product-photo.js';

// The cart prints every value of the card through esc() or as a clean number, also a quantity the server never sent.
const message = card => ({ id: 1, role: 'bot', text: 'Fallback', card });
const cart = items => ({ kind: 'block', v: 1, rev: 1, type: 'cart', items });
const item = qty => ({ name: 'Tasse', shop: 'Shop', amount: 5, qty });

// A tap that stands where another one just was does not count (a double click): between two taps of a test time goes by.
let clock;
beforeEach(() => { let at = 10_000; clock = vi.spyOn(performance, 'now').mockImplementation(() => at); clock.later = (by = 1000) => { at += by; }; });
afterEach(() => { clock.mockRestore(); for (const close of [...document.querySelectorAll('.modal.open [data-close]')].reverse()) close.click(); });

afterEach(() => { forgetViews(); setCart('', null); document.body.innerHTML = ''; });

describe('cart quantity', () => {
  it('never prints markup from a quantity', () => {
    const html = blockHtml(message(cart([item('<img src=x onerror=alert(1)>'), item('2')])));
    expect(html).not.toContain('<img src=x');
    expect(html).not.toContain('onerror');
  });

  it('shows a whole number from 1 to 99', () => {
    const feed = document.createElement('div');
    feed.innerHTML = blockHtml(message(cart([item('3'), item(0), item(250), item(2.7)])));
    expect([...feed.querySelectorAll('.blk-qty output')].map(o => o.textContent)).toEqual(['3', '1', '99', '2']);
  });
});

describe('product tiles', () => {
  const products = items => ({ kind: 'block', v: 1, rev: 1, type: 'products', items });
  const p = { name: 'Barbour Ashby Wachsjacke', shop: 'Zalando', price: '284,95 €', note: 'Vier Farben und viele Größen.' };

  it('says the number of colors once, not in the words of the Orbi too', () => {
    // Real test, 2026-12-29: "klein / 4 Farben / 4 Farben" on the tile of a speaker.
    const box = { ...p, image: 'attachment:x', features: ['klein', '4 Farben', '360-Grad-Klang'], exact: true, shown: [0], chosen: [0], options: [{ name: 'color', values: ['Schwarz', 'Blau', 'Rot', 'Grün'] }], variants: [0, 1, 2, 3].map(i => ({ pick: [i], price: '29,99 €' })) };
    const tile = one => { const feed = document.createElement('div'); feed.innerHTML = blockHtml(message(products([one, p]))); return feed.querySelector('.blk-prod'); };
    expect(tile(box).textContent.match(/4 Farben/g)).toHaveLength(1);
    expect(tile(box).textContent).toContain('360-Grad-Klang');
    expect(tile({ ...box, features: ['4 Farben'] }).textContent).toContain(p.note);
    expect(tile({ ...box, options: undefined, variants: undefined }).textContent).toContain('4 Farben'); // nobody else says it
  });

  it('never has a heading, also on an old card with a title; the title is only read out', () => {
    for (const items of [[p, p], [{ ...p, image: 'attachment:x' }]]) {
      const feed = document.createElement('div');
      feed.innerHTML = blockHtml(message({ ...products(items), title: 'Für deine Mutter um die 40 €' }));
      expect(feed.querySelector('.blk-head')).toBeNull();
      expect(feed.textContent).not.toContain('Für deine Mutter');
      expect(feed.querySelector('ul, [role="list"]').getAttribute('aria-label')).toContain('Für deine Mutter um die 40 €');
    }
  });

  it('without photos a product is one line: name, what it is, the price, one button', () => {
    const feed = document.createElement('div');
    feed.innerHTML = blockHtml(message(products([p, { ...p, note: undefined, was: '329,00 €' }])));
    const [first, second] = feed.querySelectorAll('.blk-prod');
    expect(first.querySelector('.blk-prod__note').textContent).toBe('284,95 €');
    expect(first.querySelector('.blk-prod__kind').textContent).toBe('Vier Farben und viele Größen.');
    expect(second.querySelector('.blk-prod__kind').textContent, 'without a note the shop').toBe('Zalando');
    expect(second.querySelector('.blk-prod__note').textContent).toBe('284,95 € 329,00 €');
    expect(second.querySelector('.blk-prod__note s').textContent).toBe('329,00 €');
    // Without its page it cannot lie in the cart: "Kaufen" sends its sentence at once (ADR 31).
    expect(first.querySelector('[data-buy="0"]')).not.toBeNull();
  });

  it('keeps names apart that differ only after the cut: the full name is the tooltip of the one-line name', () => {
    const names = ['Blaupunkt Bremen Autoradio DAB+ schwarz', 'Blaupunkt Bremen Autoradio DAB+ <weiß>'];
    const feed = document.createElement('div');
    feed.innerHTML = blockHtml(message(products(names.map(name => ({ ...p, name })))));
    const shown = [...feed.querySelectorAll('.blk-prod__name')];
    expect(shown.map(el => el.title)).toEqual(names);
    expect(shown.map(el => el.textContent)).toEqual(names);
    expect(feed.querySelector('.blk-prod__name b, .blk-prod__name weiß')).toBeNull(); // escaped, no markup
  });
});

describe('product card: cart and window', () => {
  const url = n => `https://www.otto.de/p/artikel-${n}`;
  const phones = [
    { name: 'Sony WH-CH720N', shop: 'Amazon', price: '59,00 €', rating: 4.4, reviews: 655, url: url(1), details: { Akku: '50 h' }, offers: [{ shop: 'Amazon', price: '59,00 €' }, { shop: 'Otto', price: '61,00 €', total: '65,95 €', delivery: 'bis Do.' }] },
    { name: 'JBL Tune', shop: 'MediaMarkt', price: '44,00 €', was: '69,99 €', rating: 4.9, reviews: 7, url: url(2) },
    { name: 'Sony MDR', shop: 'Thomann', price: '79,00 €', rating: 4.7, reviews: 2140, url: url(3) },
  ];
  const card = { kind: 'block', v: 1, rev: 1, type: 'products', title: 'Kopfhörer', items: phones };
  const mount = (onAction, shown = card) => {
    document.body.innerHTML = `<div id="feed">${blockHtml(message(shown))}</div>`;
    const feed = document.getElementById('feed');
    wire(feed, () => shown, onAction); hydrate(feed, () => shown);
    return feed;
  };
  const line = (n, shop, cents) => ({ id: `c${n}`, name: phones[n].name, shop, url: url(n + 1), qty: 1, unitCents: cents, currency: 'EUR' });

  it('every badge stands once and means something', () => {
    expect([...productBadges(phones)]).toEqual([[0, 'best'], [1, 'cheap'], [2, 'top']]); // 4.9 of 7 people is no "Bestbewertet"
    expect([...productBadges([phones[1], phones[0]])]).toEqual([[0, 'best']]); // the tip is the cheapest itself, nobody rates higher
    expect([...productBadges([phones[0], { ...phones[1], price: 'ab 44 €' }])]).toEqual([[0, 'best']]);
    expect(productBadges([phones[0]]).size).toBe(0);
  });

  it('"In den Warenkorb" asks the app, writes no message and shows what is in the cart', async () => {
    const action = vi.fn(async () => { setCart('', { items: [line(1, 'MediaMarkt', 4400)], total: '44,00 €' }); return true; });
    const feed = mount(action), sent = vi.fn();
    window.addEventListener('orbit:card-send', sent);
    feed.querySelector('[data-add="1"]').click();
    await vi.waitFor(() => expect(feed.querySelector('[data-add="1"]').textContent).toBe('Im Warenkorb'));
    expect(action.mock.calls).toEqual([[{ type: 'cartAdd', chat: '', message: 1, card: 0, item: 1, offer: null, url: url(2), price: '44,00 €' }]]);
    expect(feed.querySelector('[data-add="1"]').getAttribute('aria-label')).toContain('Im Warenkorb');
    expect(sent).not.toHaveBeenCalled();
    feed.querySelector('[data-add="1"]').click(); // the second one of a double click
    expect(cartPage()).toBeNull();
    clock.later();
    feed.querySelector('[data-add="1"]').click(); // a later tap opens the cart instead of adding it again
    expect(action).toHaveBeenCalledTimes(1);
    expect(cartPage()).not.toBeNull();
    window.removeEventListener('orbit:card-send', sent);
  });

  it('what is sold out cannot be bought anywhere and gets no badge', () => {
    const items = [['Otto', '10,00 €', 'Nicht auf Lager'], ['Otto', '30,00 €', 'Auf Lager'], ['Otto', '20,00 €', undefined]].map(([shop, price, stock], i) => ({ name: `P${i}`, shop, price, stock, url: url(i) }));
    document.body.innerHTML = blockHtml(message({ ...card, items }));
    const [gone, there] = document.querySelectorAll('.prod-add');
    expect([gone.textContent, gone.disabled, there.disabled]).toEqual(['Ausverkauft', true, false]);
    expect([...productBadges(items)]).toEqual([[2, 'cheap']]);
    const feed = mount(vi.fn(), { ...card, items });
    feed.querySelector('[data-open="0"]').click();
    const acts = [...document.querySelectorAll('.modal.open .pw [data-act="cart"], .modal.open .pw [data-act="buy"]')];
    expect(acts.map(el => el.disabled)).toEqual([true, true]);
    expect(acts[0].textContent).toBe('Ausverkauft');
  });

  it('a product that costs "ab …" goes into the cart by its choice, in the row and in the window', () => {
    const tee = { name: 'T-Shirt', shop: 'Otto', price: 'ab 19,99 €', url: url(1), exact: true, shown: [-1], chosen: [1], options: [{ name: 'size', values: ['M', 'L'] }], variants: [{ pick: [0], price: '19,99 €' }, { pick: [1], price: '24,99 €' }] };
    const feed = mount(vi.fn(), { ...card, items: [tee, { ...tee, chosen: [-1] }] });
    expect([...feed.querySelectorAll('.prod-add')].map(el => el.textContent)).toEqual(['In den Warenkorb', 'In den Warenkorb']);
    feed.querySelector('[data-open="1"]').click();
    expect(document.querySelector('.modal.open .pw-put').hidden).toBe(false);
  });

  it('the button of a row speaks of the variant it puts in, not of another one that is in the cart', async () => {
    const tee = { name: 'T-Shirt', shop: 'Otto', price: '19,99 €', url: url(1), exact: true, shown: [0], chosen: [0], options: [{ name: 'color', values: ['Weiß', 'Schwarz'] }], variants: [{ pick: [0], price: '19,99 €' }, { pick: [1], price: '19,99 €' }] };
    const action = vi.fn(async () => true), feed = mount(action, { ...card, items: [tee, { ...tee, name: 'Offen', url: url(2), chosen: [-1] }] });
    setCart('', { items: [{ ...line(0, 'Otto', 1999), variant: 'Schwarz' }, { ...line(1, 'Otto', 1999), variant: 'Weiß' }] });
    expect(feed.querySelector('[data-add="0"]').textContent).toBe('In den Warenkorb');
    expect(feed.querySelector('[data-add="1"]').textContent, 'a choice is open: it leads to the page').toBe('In den Warenkorb');
    setCart('', { items: [{ ...line(0, 'Otto', 1999), variant: 'Weiß' }] });
    expect(feed.querySelector('[data-add="0"]').textContent).toBe('Im Warenkorb');
  });

  it('the wished size is seen, bought and put into the cart when the page offers no choice', async () => {
    const shoe = { name: 'Laufschuh', shop: 'Otto', price: '89,00 €', url: url(1), variant: 'Blau, 42' };
    const action = vi.fn(() => new Promise(() => {})), feed = mount(action, { ...card, items: [shoe, { ...shoe, variant: 'Blau, 43' }] });
    expect(feed.querySelector('.blk-prod').textContent).toContain('Blau, 42');
    feed.querySelector('[data-add="0"]').click();
    expect(action).toHaveBeenLastCalledWith(expect.objectContaining({ type: 'cartAdd', item: 0, label: 'Blau, 42' }));
    // The other size is another article: it is not in the cart yet.
    expect(['0', '1'].map(i => feed.querySelector(`[data-add="${i}"]`).textContent)).toEqual(['Im Warenkorb', 'In den Warenkorb']);
    feed.querySelector('[data-open="1"]').click();
    const find = selector => document.querySelector(`.modal.open .pw ${selector}`);
    expect(find('.pw-top').textContent).toContain('Gewünscht: Blau, 43');
    expect(find('.pw-put').dataset.on).toBe('false');
    const said = [], sent = event => said.push(JSON.stringify(event.detail));
    window.addEventListener('orbit:card-send', sent);
    find('[data-act="buy"]').click();
    window.removeEventListener('orbit:card-send', sent);
    expect(said.join()).toContain('Kauf Laufschuh (Blau, 43) bei Otto');
  });

  it('what is wished beyond the choices of the page goes along with each of them, once', async () => {
    const shoe = { name: 'Laufschuh', shop: 'Otto', price: '89,00 €', url: url(1), variant: 'Blau, 42', wish: '42', exact: true, shown: [0], chosen: [0], options: [{ name: 'color', values: ['Blau', 'Rot'] }], variants: [{ pick: [0], price: '89,00 €' }, { pick: [1], price: '79,00 €' }] };
    const action = vi.fn(() => new Promise(() => {})), feed = mount(action, { ...card, items: [shoe] });
    expect(feed.querySelector('.blk-prod').textContent).toContain('Wunsch: 42');
    feed.querySelector('[data-add="0"]').click();
    expect(action).toHaveBeenLastCalledWith(expect.objectContaining({ type: 'cartAdd', label: 'Blau · Wunsch: 42', variant: [0] }));
    expect(feed.querySelector('[data-add="0"]').textContent).toBe('Im Warenkorb');
    feed.querySelector('[data-open="0"]').click();
    const find = selector => document.querySelector(`.modal.open .pw ${selector}`);
    expect(find('.pw-wish').textContent).toBe('Gewünscht: 42');
    const said = [], sent = event => said.push(JSON.stringify(event.detail));
    window.addEventListener('orbit:card-send', sent);
    find('[data-act="buy"]').click();
    window.removeEventListener('orbit:card-send', sent);
    expect(said.join()).toContain('Kauf Laufschuh (Farbe: Blau, Wunsch: 42) bei Otto');
  });

  it('the window shows another product in place and puts the chosen offer into the cart', async () => {
    const action = vi.fn(() => new Promise(() => {})), feed = mount(action);
    feed.querySelector('[data-open="0"]').click();
    const find = selector => document.querySelector(`.modal.open .pw ${selector}`);
    expect(find('.pw-name').textContent).toBe('Sony WH-CH720N');
    find('[data-offer="1"]').click();
    expect(find('.pw-price').textContent).toContain('61,00 €');
    find('[data-act="cart"]').click();
    expect(action).toHaveBeenLastCalledWith(expect.objectContaining({ type: 'cartAdd', item: 0, offer: 1, url: url(1), price: '61,00 €' }));
    // In the cart from Otto, at once: the same product at Amazon is not.
    expect(find('.pw-put').dataset.on).toBe('true');
    expect(find('.cart-pill').dataset.open).toBe('true');
    find('[data-offer="0"]').click();
    expect(find('.pw-put').dataset.on).toBe('false');
    expect(find('[data-act="cart"]').textContent).toBe('In den Warenkorb');
    find('[data-show="2"]').click();
    expect(find('.pw-name').textContent).toBe('Sony MDR');
    expect(document.querySelectorAll('.modal.open')).toHaveLength(1);
  });

  it('only one fixed price can go into the cart, the others are asked for', () => {
    const items = ['ab 44 €', '12,99 €/Monat', '44,90 – 59 €', '1.299,00 €'].map((price, i) => ({ name: `P${i}`, shop: 'Otto', price, url: url(i) }));
    document.body.innerHTML = blockHtml(message({ ...card, items }));
    expect([...document.querySelectorAll('.prod-add')].map(el => el.textContent.trim())).toEqual(['Kaufen', 'Kaufen', 'Kaufen', 'In den Warenkorb']);
  });

  const rowsNow = () => [...cartPage().querySelectorAll('.cart-row')].filter(row => !row.closest('.is-gone'));
  const cartPage = () => document.querySelector('.modal.open .cart-page');
  const steps = (key, by) => cartPage().querySelector(`[data-row^="${CSS.escape(url(key + 1))}"]:not(.is-gone) [data-q$=":${by}"]`);
  const three = [line(0, 'Otto', 6100), line(1, 'MediaMarkt', 4400), { ...line(2, 'Otto', 7900), variant: 'Schwarz · M' }];
  const openWith = (items, action = vi.fn(async () => true)) => {
    const feed = mount(action);
    setCart('', { items });
    feed.querySelector('[data-add="0"]').click(); // it is in the cart: a tap shows it
    return { feed, action };
  };

  it('the cart has one card per shop with its sum, and says what it costs without shipping', () => {
    openWith([{ ...three[0], qty: 2 }, ...three.slice(1)]);
    const shops = [...cartPage().querySelectorAll('.cart-shop')];
    expect(shops.map(el => [el.querySelector('.cart-shop__head b').textContent, el.querySelector('.cart-shop__sum').textContent, el.querySelectorAll('.cart-row').length])).toEqual([['Otto', '201,00 €', 2], ['MediaMarkt', '44,00 €', 1]]);
    expect([...shops[0].querySelectorAll('.cart-row__cost')].map(el => el.textContent)).toEqual(['61,00 €', '79,00 € Schwarz · M']);
    expect(cartPage().querySelector('.cart-bar__text').textContent).toBe('4 Artikel245,00 € · ohne Versand');
    const usd = blockHtml(message(cart([{ name: 'Kabel', shop: 'B&H', amount: 12.99, qty: 2, currency: 'USD' }])));
    expect(usd).toContain('25,98 $');
  });

  it('two quick taps on the card in the chat add up, although it is drawn anew only after the answer', async () => {
    const row = { id: 7, name: 'Tasse', shop: 'Shop', url: 'https://shop.example/tasse', unitCents: 500, qty: 1 };
    const answers = [], action = vi.fn(() => new Promise(resolve => { answers.push(resolve); }));
    setCart('', { items: [row] });
    document.body.innerHTML = `<div id="feed">${blockHtml(message(cart([{ ...item(1), id: '7' }])))}</div>`;
    const feed = document.querySelector('#feed');
    wire(feed, () => cart([{ ...item(1), id: '7' }]), action);
    const more = feed.querySelector('[data-q="0:1"]');
    more.click(); more.click();
    expect(action.mock.calls).toEqual([[{ type: 'cartQty', chat: '', item: 7, qty: 2 }]]);
    setCart('', { items: [{ ...row, qty: 2 }] }); answers[0](true);
    await vi.waitFor(() => expect(action).toHaveBeenLastCalledWith({ type: 'cartQty', chat: '', item: 7, qty: 3 }));
  });

  it('two currencies are never added up', () => {
    openWith([three[0], { ...three[2], currency: 'USD' }]);
    expect(cartPage().querySelector('[data-total]').textContent).toBe('61,00 € + 79,00 $');
    expect(cartPage().querySelector('.cart-shop__sum').textContent).toBe('61,00 € + 79,00 $');
  });

  it('a quantity shows at once in the row, its shop and the total; quick steps ask one after the other', async () => {
    const answers = [], action = vi.fn(() => new Promise(resolve => { answers.push(resolve); }));
    openWith(three, action);
    const text = selector => cartPage().querySelector(selector).textContent, bin = () => steps(0, -1).hasAttribute('data-bin');
    expect(bin()).toBe(true);
    steps(0, 1).click(); steps(0, 1).click();
    expect([text('output'), text('.cart-shop__sum'), text('[data-total]'), text('[data-pieces]')]).toEqual(['3', '262,00 €', '306,00 €', '5 Artikel']);
    expect(bin()).toBe(false);
    expect(action.mock.calls).toEqual([[{ type: 'cartQty', chat: '', item: 'c0', qty: 2 }]]);
    setCart('', { items: [{ ...three[0], qty: 2 }, ...three.slice(1)] }); answers[0](true); // the answer to the first step does not take the second one back
    await vi.waitFor(() => expect(action).toHaveBeenCalledTimes(2));
    expect(text('output')).toBe('3');
    expect(action).toHaveBeenLastCalledWith({ type: 'cartQty', chat: '', item: 'c0', qty: 3 });
    answers[1](false); // it did not work: back to what the server has
    await vi.waitFor(() => expect(text('output')).toBe('2'));
    expect(text('[data-total]')).toBe('245,00 €');
  });

  it('the minus that turns into the bin takes no second click of a double click', () => {
    const { action } = openWith([{ ...three[0], qty: 2 }]);
    steps(0, -1).click(); steps(0, -1).click();
    expect(action).toHaveBeenCalledTimes(1);
    expect(cartPage().querySelector('output').textContent).toBe('1');
    clock.later(); steps(0, -1).click();
    expect(cartPage().classList.contains('is-empty')).toBe(true);
  });

  it('a double click on the bin takes out one item, not the next one as well, and the focus goes to the next row', async () => {
    const { action } = openWith(three);
    steps(0, -1).focus(); steps(0, -1).click();
    expect(document.activeElement.closest('.cart-row').dataset.row).toContain(url(3));
    steps(2, -1).click(); // the bin of the next row lies there now
    expect(action.mock.calls).toEqual([[{ type: 'cartQty', chat: '', item: 'c0', qty: 0 }]]);
    clock.later(); steps(2, -1).click();
    expect(action).toHaveBeenLastCalledWith({ type: 'cartQty', chat: '', item: 'c2', qty: 0 });
  });

  it('the Orbi changes the open cart: rows come and go in place', () => {
    openWith(three.slice(0, 2));
    const kept = cartPage().querySelector('.cart-row');
    setCart('', { items: [{ ...three[0], qty: 5 }, three[2]] });
    expect(cartPage().querySelector('.cart-row')).toBe(kept);
    expect(rowsNow().map(el => el.querySelector('output').textContent)).toEqual(['5', '1']);
    expect(cartPage().querySelector('.cart-shop[data-shop="mediamarkt"]').classList.contains('is-gone')).toBe(true);
  });

  it('one shop under two names is one group, two sites are two', () => {
    const shops = (...names) => { setCart('', { items: names.map((shop, i) => ({ ...three[0], id: `s${i}`, url: url(i + 20), shop })) }); return [...cartPage().querySelectorAll('.cart-shop:not(.is-gone)')].map(el => [el.querySelector('b').textContent, el.querySelectorAll('.cart-row').length]); };
    openWith(three.slice(0, 1));
    expect(shops('21run.com')).toEqual([['21run.com', 1]]);
    expect(shops('21run.com', '21run')).toEqual([['21run', 2]]); // the open window takes the row into the group it has
    expect(shops('Otto', 'www.otto.de', 'Shop.co.uk', 'shop')).toEqual([['Otto', 2], ['shop', 2]]);
    expect(shops('amazon.de', 'amazon.com')).toEqual([['amazon.de', 1], ['amazon.com', 1]]);
  });

  it('the empty cart stays open, says so and gives the focus to the ×; it closes when one closes it', () => {
    openWith(three.slice(0, 1));
    steps(0, -1).focus(); steps(0, -1).click();
    expect(cartPage().querySelector('.cart-empty').getAttribute('aria-hidden')).toBe('false');
    expect(cartPage().querySelector('.cart-more').hidden).toBe(true);
    expect(cartPage().querySelector('.cart-foot').inert).toBe(true);
    expect(document.activeElement).toBe(cartPage().querySelector('[data-close]'));
    document.activeElement.click();
    expect(cartPage()).toBeNull();
  });

  it('"Zur Kasse" writes one message, also with a double click, and none right after a row went', () => {
    const sent = vi.fn(), order = () => document.querySelector('.cart-page [data-act="order"]');
    window.addEventListener('orbit:card-send', sent);
    openWith(three);
    steps(0, -1).click(); order().click();
    expect(sent).not.toHaveBeenCalled();
    clock.later(); const button = order(); button.click(); button.click();
    expect(sent).toHaveBeenCalledTimes(1);
    expect(sent.mock.calls[0][0].detail.text).toBe('Bereite die Bestellung aus meinem Warenkorb vor.');
    expect(cartPage()).toBeNull();
    window.removeEventListener('orbit:card-send', sent);
  });

  it('"Warenkorb leeren" asks first, then empties at once; when that fails everything is back', async () => {
    let answer;
    const { action } = openWith(three, vi.fn(() => new Promise(resolve => { answer = resolve; })));
    cartPage().querySelector('.cart-more').click();
    document.querySelector('.context-menu__menu [data-key="clear"]').click();
    await vi.waitFor(() => expect(document.querySelector('.modal.open [data-yes]')).not.toBeNull());
    expect(action).not.toHaveBeenCalled();
    document.querySelector('.modal.open [data-yes]').click();
    await vi.waitFor(() => expect(action.mock.calls).toEqual([[{ type: 'cartClear', chat: '' }]]));
    expect(cartPage().classList.contains('is-empty')).toBe(true);
    answer(false);
    await vi.waitFor(() => expect(cartPage().classList.contains('is-empty')).toBe(false));
    expect(rowsNow()).toHaveLength(3);
  });

  it('the page of a product: the button turns into the steps and back, the cart opens over it', async () => {
    const answers = [], action = vi.fn(() => new Promise(resolve => { answers.push(resolve); })), feed = mount(action);
    const pw = selector => document.querySelector(`.modal.open .pw ${selector}`), press = by => pw(`.cart-steps [data-q$=":${by}"]`);
    feed.querySelector('[data-open="1"]').click();
    expect(pw('.cart-pill').dataset.open).toBe('false');
    pw('[data-act="cart"]').focus(); pw('[data-act="cart"]').click();
    expect(pw('.pw-put').dataset.on).toBe('true');
    expect(document.activeElement).toBe(press(1));
    press(-1).click(); // the second click of a double click
    expect(pw('.pw-put').dataset.on).toBe('true');
    press(1).click(); // before the server has it: asked for as soon as it is in
    expect(pw('.cart-steps output').textContent).toBe('2');
    expect(pw('.cart-pill').textContent).toBe('2');
    expect(action).toHaveBeenCalledTimes(1);
    setCart('', { items: [line(1, 'MediaMarkt', 4400)] }); answers[0](true);
    await vi.waitFor(() => expect(action).toHaveBeenLastCalledWith({ type: 'cartQty', chat: '', item: 'c1', qty: 2 }));
    setCart('', { items: [{ ...line(1, 'MediaMarkt', 4400), qty: 2 }] }); answers[1](true);
    await new Promise(resolve => { setTimeout(resolve); });
    pw('.cart-pill').focus(); pw('.cart-pill').click();
    expect(cartPage()).not.toBeNull();
    cartPage().querySelector('[data-close]').click();
    expect(pw('.pw-name').textContent, 'back on the page of the product').toBe('JBL Tune');
    expect(document.activeElement).toBe(pw('.cart-pill'));
    setCart('', { items: [line(1, 'MediaMarkt', 4400)] }); clock.later();
    press(-1).click();
    expect(pw('.pw-put').dataset.on).toBe('false');
    expect(pw('.cart-pill').dataset.open).toBe('false');
    pw('[data-act="cart"]').click(); // again the second click of a double click
    expect(action).toHaveBeenCalledTimes(3);
  });

  it('"Zur Kasse" in the cart over a product leaves both', () => {
    const feed = mount(vi.fn(async () => true));
    setCart('', { items: three });
    feed.querySelector('[data-open="1"]').click();
    document.querySelector('.pw .cart-pill').click();
    cartPage().querySelector('[data-act="order"]').click();
    expect(document.querySelector('.modal.open')).toBeNull();
  });

  it('a small picture has a grey place until it is there, also when it never comes', () => {
    document.body.innerHTML = gallery({ name: 'Buds', images: ['attachment:a1', 'attachment:b2', 'attachment:c3'] });
    wireGallery(document.body);
    const thumbs = [...document.querySelectorAll('.blk-gal__thumb')], waiting = () => thumbs.map(el => el.classList.contains('is-loading'));
    expect(waiting()).toEqual([true, true, true]);
    thumbs[0].firstElementChild.dispatchEvent(new Event('load'));
    thumbs[1].firstElementChild.dispatchEvent(new Event('error'));
    expect(waiting()).toEqual([false, false, true]);
  });

  describe('with photos', () => {
    const shown = { ...card, items: phones.map((p, i) => ({ ...p, brand: p.name.split(' ')[0], image: `attachment:p${i}`, note: `Satz ${i}`, pros: ['leicht'] })) };
    const mountShown = (items = shown.items) => {
      const own = { ...shown, items };
      document.body.innerHTML = `<div id="feed">${blockHtml(message(own))}</div>`;
      const feed = document.getElementById('feed');
      wire(feed, () => own, vi.fn(async () => true)); hydrate(feed, () => own);
      return { feed, own };
    };
    const shownName = () => document.querySelector('.modal.open .pw-name')?.textContent;

    it('a tile is one button with name, price, what sets it apart and shop; a tap opens its window and the focus comes back', () => {
      const { feed, own } = mountShown();
      const tiles = [...feed.querySelectorAll('.prod-strip .blk-prod')];
      expect(tiles.map(el => el.querySelector('.blk-prod__name').textContent)).toEqual(['Sony WH-CH720N', 'JBL Tune', 'Sony MDR']);
      expect(tiles.every(el => el.querySelectorAll('button').length === 1), 'nothing to press inside a tile').toBe(true);
      expect(tiles[1].querySelector('.blk-prod__note').textContent).toBe('44,00 € 69,99 €');
      expect(tiles[1].querySelector('.blk-prod__why').textContent, 'without features the words of the Orbi').toBe('Satz 1');
      expect(tiles.map(el => el.querySelector('.prod-badge')?.textContent), 'the tip is marked on its photo').toEqual(expect.arrayContaining(['Empfohlen']));
      expect(tiles[1].querySelector('.blk-shop__name').textContent).toBe('MediaMarkt');
      feed.querySelector('[data-open="1"]').focus(); feed.querySelector('[data-open="1"]').click();
      expect(shownName()).toBe('JBL Tune');
      document.querySelector('.modal.open [data-show="2"]').click();
      expect(shownName()).toBe('Sony MDR');
      document.querySelector('.modal.open [data-close]').click();
      expect(document.activeElement).toBe(feed.querySelector('[data-open="1"]'));
      feed.innerHTML = blockHtml(message(own)); hydrate(feed, () => own); // a new message draws the chat anew
      expect(feed.querySelectorAll('.prod-strip .blk-prod')).toHaveLength(3);
    });

    it('a tile shows at most two features, each on its own line, and the rating beside the price', () => {
      const { feed } = mountShown(shown.items.map(p => ({ ...p, features: ['Noise-Cancelling', '50 h Akku', 'faltbar'], rating: 4.4, reviews: 655 })));
      const tile = feed.querySelector('.prod-strip .blk-prod');
      expect([...tile.querySelectorAll('.blk-prod__fact')].map(el => el.textContent)).toEqual(['Noise-Cancelling', '50 h Akku']);
      expect(tile.querySelector('.blk-prod__cost .blk-rating').textContent).toBe('4,4');
    });

    it('the arrow keys go through the tiles', () => {
      const { feed } = mountShown(), key = name => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true }));
      feed.querySelector('[data-open="0"]').focus();
      key('ArrowRight'); key('ArrowRight'); key('ArrowRight');
      expect(document.activeElement.dataset.open).toBe('2');
      key('ArrowLeft');
      expect(document.activeElement.dataset.open).toBe('1');
      expect(document.querySelector('.modal.open'), 'an arrow key opens nothing').toBeNull();
    });

    it('a card the Orbi replaced while its window was open: the window keeps its own products and closes cleanly', () => {
      const { feed } = mountShown(), fresh = { ...shown, rev: 2, items: [...shown.items].reverse() };
      feed.querySelector('[data-open="0"]').click();
      feed.innerHTML = blockHtml(message(fresh)); hydrate(feed, () => fresh);
      document.querySelector('.modal.open [data-show="1"]').click();
      expect(shownName()).toBe('JBL Tune');
      document.querySelector('.modal.open [data-close]').click();
      expect(document.querySelector('.modal.open')).toBeNull();
      expect(feed.querySelector('.blk-prod__name').textContent).toBe('Sony MDR');
      expect(feed.querySelector('.is-waiting'), 'no photo of the new card waits for one of the old').toBeNull();
    });

    it('a photo that cannot be loaded leaves the logo of the shop', () => {
      const { feed } = mountShown(), box = feed.querySelector('.blk-prod .prod-ph');
      box.querySelector('img').dispatchEvent(new Event('error'));
      expect(box.querySelector('img.prod-ph__img')).toBeNull();
      expect(box.querySelector('.prod-ph__else').hidden).toBe(false);
      expect(box.querySelector('.brand-logo, .blk-logo')).not.toBeNull();
    });

    it('a product is on its way into the cart once, also when its window is opened again', async () => {
      const { feed, own } = mountShown();
      let there;
      const action = vi.fn(() => new Promise(resolve => { there = resolve; }));
      const other = feed.cloneNode(true); feed.replaceWith(other); other.innerHTML = blockHtml(message(own)); wire(other, () => own, action); hydrate(other, () => own);
      const put = () => document.querySelector('.modal.open [data-act="cart"]').click();
      other.querySelector('[data-open="0"]').click();
      put();
      document.querySelector('.modal.open [data-close]').click();
      other.querySelector('[data-open="0"]').click();
      put();
      expect(action).toHaveBeenCalledTimes(1);
      there(true); await new Promise(resolve => { setTimeout(resolve); });
      clock.later(); put(); // the server does not have it after all
      expect(action).toHaveBeenCalledTimes(2);
      there(true); await new Promise(resolve => { setTimeout(resolve); });
    });

    it('what is in the cart has its tick on the photo', () => {
      const { feed } = mountShown(), ticks = () => [...feed.querySelectorAll('.prod-tick')].map(el => !el.hidden);
      expect(ticks()).toEqual([false, false, false]);
      setCart('', { items: [line(2, 'Thomann', 7900)], total: '79,00 €' });
      expect(ticks()).toEqual([false, false, true]);
      expect(feed.querySelector('[data-open="2"]').getAttribute('aria-label')).toBe('Sony MDR · Thomann · 79,00 € · Im Warenkorb');
        setCart('', { items: [], total: '' });
      expect(ticks()).toEqual([false, false, false]);
      expect(feed.querySelector('[data-open="2"]').getAttribute('aria-label')).toBe('Sony MDR · Thomann · 79,00 €');
    });

    it('a card keeps six before "Alle zeigen"', () => {
      forgetViews();
      const { feed } = mountShown(Array.from({ length: 12 }, (_, i) => ({ ...shown.items[0], name: `Sony ${i + 10}`, url: url(20 + i) })));
      expect(feed.querySelectorAll('.prod-strip .blk-prod')).toHaveLength(6);
      feed.querySelector('[data-all]').click();
      expect(feed.querySelectorAll('.prod-strip .blk-prod')).toHaveLength(12);
      expect(document.activeElement.dataset.open).toBe('6');
    });
  });

  it('finds the product in its photo: the empty rim goes, a light ground becomes white, a scene stays whole', async () => {
    const draw = async paint => {
      const canvas = document.createElement('canvas'), image = new Image();
      canvas.width = 400; canvas.height = 200;
      paint(canvas.getContext('2d'));
      image.src = canvas.toDataURL('image/png');
      await image.decode();
      return measure(image);
    };
    const on = (ground, colour) => pen => { if (ground) { pen.fillStyle = ground; pen.fillRect(0, 0, 400, 200); } pen.fillStyle = colour; pen.fillRect(100, 50, 100, 100); };
    for (const ground of ['#ffffff', '#f2f2f2', null]) {
      const look = await draw(on(ground, '#1040c0'));
      expect(look.scene, `${ground}`).toBe(false);
      for (const [key, value] of [['cx', .375], ['cy', .5], ['bw', .25], ['bh', .5]]) expect(Math.abs(look[key] - value), `${ground} ${key}`).toBeLessThan(.06); // measured on a small copy
    }
    expect((await draw(on('#f2f2f2', '#202020'))).lift).toBeCloseTo(255 / 242, 2);
    expect((await draw(on('#305020', '#d0a040'))).scene, 'a dark ground is a scene').toBe(true);
    expect((await draw(pen => { for (let x = 0; x < 400; x += 20) { pen.fillStyle = `hsl(${x} 60% 60%)`; pen.fillRect(x, 0, 20, 200); } })).scene).toBe(true);
    expect((await draw(on('#ffffff', '#ffffff'))), 'an empty picture is shown as it is').toMatchObject({ scene: false, bw: 1, bh: 1 });
  });

  it('the logo is the one of the shop, not of the comparison page', () => {
    const page = 'https://www.idealo.de/preisvergleich/OffersOfProduct/1.html';
    expect(shopOf('Kaffeeladen', page)).toMatchObject({ url: '', domain: '' });
    expect(shopOf('expert.de', page)).toMatchObject({ url: '', domain: 'expert.de' });
    expect(shopOf('Amazon Marketplace', page).name).toBe('Amazon');
    expect(shopOf('Nothing Store', 'https://de.nothing.tech/products/ear-a').url).toContain('nothing.tech');
  });
});

describe('"Ja, wurde bezahlt"', () => {
  const unclear = { kind: 'block', v: 1, type: 'order', orderId: 'o1', state: 'unknown', shop: 'Shop', total: '5,00 €', items: [] };

  it('asks once while the answer is out and is free again when it failed', async () => {
    const feed = document.createElement('div'), calls = [];
    let answer;
    feed.innerHTML = `<div data-message-id="1">${blockHtml(message(unclear))}</div>`;
    document.body.append(feed);
    wire(feed, () => unclear, action => { calls.push(action); return new Promise(resolve => { answer = resolve; }); });
    const button = feed.querySelector('[data-paid]');
    button.click(); clock.later(); button.click(); button.click();
    expect(calls).toHaveLength(1);
    expect(button.disabled).toBe(true);
    answer(false);
    await vi.waitFor(() => expect(button.disabled).toBe(false));
    button.click();
    expect(calls).toHaveLength(2);
  });
});
