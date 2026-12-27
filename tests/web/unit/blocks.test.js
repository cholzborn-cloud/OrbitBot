import { afterEach, describe, expect, it, vi } from 'vitest';
import { AREAS } from '../gallery/neu-flows.js';
import { blockCard } from '../gallery/neu-cards.js';
import { speak } from '../../../crates/server/assets/core/i18n.js';
import { dateOf, joinCalendars, pagesOf } from '../../../crates/server/assets/core/blocks-calendar.js';
import { whenOf } from '../../../crates/server/assets/core/blocks-day.js';
import { stopsOf } from '../../../crates/server/assets/core/blocks-flights.js';
import { BLOCK_TYPES, blockHtml, blockParts, forgetViews, hydrate, imageSrc, renderBlock, safeUrl, wire, wholePictures } from '../../../crates/server/assets/core/blocks.js';

// Every card of the step 7 gallery flows, in the stored shape.
const flowCards = () => {
  const art = {}, cards = [];
  for (const area of AREAS) for (const flow of area.flows) for (const [, messages] of flow.states) for (const m of messages) if (m.w) cards.push({ flow: flow.id, card: blockCard(m.w, art) });
  return cards;
};
const message = (card, id = 1) => ({ id, role: 'bot', text: 'Fallback', card });
const inert = html => new DOMParser().parseFromString(`<body>${html}</body>`, 'text/html');
const attributesOf = doc => [...doc.querySelectorAll('*')].flatMap(el => [...el.attributes].map(a => [el.localName, a.name, a.value]));

// A closed dialog leaves a faded ghost (inert) for a moment; only the live one counts.
const dialogs = () => document.querySelectorAll('.modal:not([inert]) .blk-dialog');

afterEach(() => {
  for (const dialog of dialogs()) dialog.querySelector('[data-close]')?.click();
  forgetViews(); document.body.innerHTML = '';
});

describe('block cards: drawing', () => {
  it('splits a message after every card with a text under it, keeping each card\'s index', () => {
    const grid = after => ({ kind: 'block', v: 1, rev: 1, type: 'grid', columns: ['a'], rows: [['x']], ...(after === undefined ? {} : { afterText: after }) });
    // No text under any card: one part, the same HTML as blockHtml().
    const plain = message({ kind: 'stack', v: 1, rev: 2, cards: [grid(), grid()] });
    expect(blockParts(plain)).toEqual([{ html: blockHtml(plain), after: '' }]);
    // One card with a text under it.
    const single = message(grid('  Mein Tipp: der erste.  '));
    expect(blockParts(single)).toEqual([{ html: blockHtml(single), after: 'Mein Tipp: der erste.' }]);
    // A stack: the parts end after cards 0 and 2; the last card has none.
    const parts = blockParts(message({ kind: 'stack', v: 1, rev: 4, cards: [grid('Erst das.'), grid(), grid('Dann das.'), grid(' ')] }));
    expect(parts.map(p => p.after)).toEqual(['Erst das.', 'Dann das.', '']);
    const doc = inert(parts.map(p => p.html).join(''));
    expect([...doc.querySelectorAll('.blk[data-block]')].map(el => el.dataset.card ?? '0')).toEqual(['0', '1', '2', '3']);
    // Two cards in a part keep the stack frame; a single card stands alone.
    expect(inert(parts[1].html).querySelector('.blk-stack')).not.toBeNull();
    expect(inert(parts[0].html).querySelector('.blk-stack')).toBeNull();
  });

  it('marks a card of the same kind as the one above it, so the two join into a group', () => {
    const grid = { kind: 'block', v: 1, rev: 1, type: 'grid', columns: ['a'], rows: [['x']] };
    const table = { kind: 'block', v: 1, rev: 1, type: 'table', place: 'Sal', people: 2, when: 'Mi., 19:00' };
    const marks = cards => [...inert(blockHtml(message({ kind: 'stack', v: 1, rev: 1, cards }))).querySelectorAll('.blk[data-block]')].map(el => el.classList.contains('blk--again'));
    expect(marks([grid, grid, table, grid, grid, grid])).toEqual([false, true, false, false, true, true]);
    // A text under a card ends the group: the next card starts anew.
    const parts = blockParts(message({ kind: 'stack', v: 1, rev: 2, cards: [{ ...grid, afterText: 'So.' }, grid] }));
    expect(parts.map(p => p.html).join('')).not.toContain('blk--again');
  });

  it('draws every card of the gallery flows', () => {
    const found = new Set();
    for (const { flow, card } of flowCards()) {
      if (card.kind === 'line') continue;
      const html = blockHtml(message(card));
      expect(html, flow).toContain('data-block');
      expect(html, `${flow} ${card.type}`).not.toContain('Diese Karte lässt sich nicht anzeigen');
      found.add(card.type);
    }
    expect([...found].sort()).toEqual(['calendar', 'cart', 'flights', 'grid', 'hotels', 'order', 'parcel', 'places', 'products', 'table', 'weather']);
  });

  it('draws the map stub and knows all eleven types', () => {
    const map = { kind: 'block', v: 1, rev: 1, type: 'map', title: 'Alfama', items: [{ name: 'Antú', lat: 38.7118, lon: -9.1303 }] };
    expect(blockHtml(message(map))).toContain('Antú');
    expect(BLOCK_TYPES().sort()).toEqual(['calendar', 'cart', 'flights', 'grid', 'hotels', 'map', 'order', 'parcel', 'places', 'products', 'table', 'weather']);
  });

  it('never prints style= or an on…= handler', () => {
    for (const { flow, card } of flowCards()) {
      if (card.kind === 'line') continue;
      const html = blockHtml(message(card));
      expect(html, flow).not.toMatch(/\sstyle\s*=/i);
      expect(html, flow).not.toMatch(/\son\w+\s*=/i);
      expect(html, flow).not.toMatch(/javascript:/i);
    }
  });

  it('shows "Diese Karte lässt sich nicht anzeigen" for an unknown version, type or kind', () => {
    const good = flowCards().find(c => c.card.type === 'grid').card;
    for (const card of [{ ...good, v: 2 }, { ...good, type: 'carousel' }, { ...good, kind: 'other' }, { ...good, type: '__proto__' }]) {
      expect(blockHtml(message(card))).toContain('Diese Karte lässt sich nicht anzeigen');
    }
  });

  it('survives a card with missing data instead of throwing', () => {
    const html = blockHtml(message({ kind: 'block', v: 1, type: 'products' }));
    expect(html).toContain('Diese Karte lässt sich nicht anzeigen');
  });
});

describe('block cards: escaping', () => {
  const bad = '<img src=x onerror=alert(1)>';
  const hostile = () => ({
    kind: 'block', v: 1, rev: 1, type: 'products',
    items: [{ name: bad, shop: '" onmouseover="alert(1)', color: '#d6001c" onmouseover="x', price: bad, was: bad, image: 'javascript:alert(1)', note: bad, brand: bad, url: 'javascript:alert(1)', details: { [bad]: bad } }],
  });

  it('keeps hostile text, colours, pictures and links inert', () => {
    const doc = inert(blockHtml(message(hostile())));
    for (const [tag, name, value] of attributesOf(doc)) {
      expect(name, `${tag} ${name}`).not.toMatch(/^(on|style$)/);
      if (name === 'src') expect(value).toMatch(/^\/api\//);
      if (name === 'href') expect(value).not.toMatch(/^javascript:/i);
    }
    expect(doc.querySelector('img[src="x"]')).toBeNull();
    expect(doc.body.textContent).toContain(bad);
    expect(doc.querySelector('[data-c]')).toBeNull();
  });

  it('escapes every field of the other types', () => {
    for (const { card } of flowCards()) {
      if (card.kind === 'line') continue;
      const text = JSON.stringify(card).replaceAll(/"(?:[^"\\]|\\.)*"/g, s => (s.length > 8 && !s.startsWith('"attachment:') && !s.startsWith('"#') ? JSON.stringify(`${JSON.parse(s)}${bad}`) : s));
      const doc = inert(blockHtml(message(JSON.parse(text))));
      expect(doc.querySelector('img[src="x"]'), card.type).toBeNull();
      expect(attributesOf(doc).filter(([, name]) => /^on/.test(name)), card.type).toEqual([]);
    }
  });

  it('only lets https links and attachment or tile pictures through', () => {
    expect(safeUrl('https://shop.example/a?b=1')).toBe('https://shop.example/a?b=1');
    for (const url of ['http://shop.example', 'javascript:alert(1)', 'data:text/html,x', '//evil.example', 'not a url']) expect(safeUrl(url)).toBe('');
    expect(imageSrc('attachment:abc-1')).toBe('/api/attachments/abc-1');
    for (const src of ['https://evil.example/a.png', 'data:image/svg+xml,<svg/>', 'attachment:a/b', '/api/map', '/api/tiles/12/2200/1400.png', 'javascript:1', '']) expect(imageSrc(src), src).toBe('');
  });
});

describe('block cards: hydrate', () => {
  it('sets --c only for a valid #rrggbb colour', () => {
    const root = document.createElement('div');
    root.innerHTML = '<i id="ok" data-c="#d6001c"></i><i id="short" data-c="#fff"></i><i id="name" data-c="red"></i><i id="inject" data-c="#d6001c; background:red"></i>';
    hydrate(root);
    expect(root.querySelector('#ok').style.getPropertyValue('--c')).toBe('#d6001c');
    for (const id of ['short', 'name', 'inject']) expect(root.querySelector(`#${id}`).style.getPropertyValue('--c'), id).toBe('');
  });

  it('sets --l, --r and --w only for finite numbers and keeps them between 0 and 100 %', () => {
    const root = document.createElement('div');
    root.innerHTML = '<i id="a" data-l="12.5" data-r="40" data-w="65"></i><i id="b" data-w="abc" data-l="NaN" data-r=""></i><i id="c" data-w="400"></i><i id="d" data-w="-5"></i>';
    hydrate(root);
    const get = (id, prop) => root.querySelector(`#${id}`).style.getPropertyValue(prop);
    expect(get('a', '--l')).toBe('12.5%');
    expect(get('a', '--r')).toBe('40%');
    expect(get('a', '--w')).toBe('65%');
    for (const prop of ['--w', '--l', '--r']) expect(get('b', prop), prop).toBe('');
    expect(get('c', '--w')).toBe('100%');
    expect(get('d', '--w')).toBe('0%');
  });

  it('turns the colours and widths of a drawn card into custom properties', () => {
    const { card } = flowCards().find(c => c.card.type === 'calendar');
    const host = document.createElement('div');
    renderBlock(host, card, 7);
    expect(host.querySelector('.blk-event__box').style.getPropertyValue('--c')).toBe(card.items[0].color);
    const weather = flowCards().find(c => c.card.type === 'weather').card;
    renderBlock(host, weather, 8);
    expect(host.querySelector('.blk-bar i').style.getPropertyValue('--l')).toMatch(/%$/);
    expect(host.querySelector('.blk-bar i').getAttribute('style')).toContain('--l');
  });

  it('a weather card for another day has no hourly row and starts its day list with that day', () => {
    const base = flowCards().find(c => c.card.type === 'weather').card;
    const day = (name) => ({ ...base.days[0], day: name });
    const card = { ...base, focus: 1, days: [day('Heute'), day('Fr.'), day('Sa.')] };
    const host = document.createElement('div');
    renderBlock(host, card, 9);
    expect(host.querySelector('.blk-wx__hours')).toBeNull();
    const rows = [...host.querySelectorAll('.blk-wx__days li')];
    expect(rows.map(r => r.firstElementChild.textContent)).toEqual(['Fr.', 'Sa.']);
    expect(rows[0].classList.contains('is-today')).toBe(true);
    renderBlock(host, { ...card, focus: 0 }, 10);
    expect(host.querySelector('.blk-wx__hours')).not.toBeNull();
    expect(host.querySelectorAll('.blk-wx__days li')).toHaveLength(3);
  });
});

describe('block cards: buttons', () => {
  const mount = (card, onAction) => {
    document.body.innerHTML = '<form id="chatForm"><textarea id="chatInput"></textarea></form><div id="feed" data-chat-key="bot:a"></div>';
    document.getElementById('chatForm').addEventListener('submit', event => event.preventDefault());
    const feed = document.getElementById('feed');
    feed.innerHTML = blockHtml(message(card, 5));
    hydrate(feed);
    wire(feed, id => (id === '5' ? card : null), onAction);
    return feed;
  };
  const input = () => document.getElementById('chatInput');
  const ask = () => document.querySelector('.modal.open:not([inert]) .blk-ask');
  const acceptRequest = () => {
    const sent = vi.fn(event => event.preventDefault());
    window.addEventListener('orbit:card-send', sent, { once: true });
    return sent;
  };
  const cardOf = type => flowCards().find(c => c.card.type === type).card;
  /** Without pictures the products are a list, and every row has its own button; with pictures the button is in the window. */
  const listed = () => { const card = cardOf('products'); return { ...card, items: card.items.map(({ image, images, ...p }) => p) }; };

  it('without a picture: products are a list with the shop logos, no picture column on hotels and places; no "/Nacht" without a price (2026-12-14)', () => {
    const products = mount({ kind: 'block', v: 1, rev: 1, type: 'products', items: [{ name: 'Radio', shop: 'Otto', price: '1 €' }] });
    expect(products.querySelector('.blk-list .blk-prod .brand-logo, .blk-list .blk-prod .blk-logo')).not.toBeNull();
    expect(products.querySelector('.prod-hero, .prod-ph'), 'no empty picture box').toBeNull();
    document.body.innerHTML = '';
    const hotels = mount({ kind: 'block', v: 1, rev: 1, type: 'hotels', title: 'Miami', nights: '3 Nächte', total: 3, items: [
      { name: 'Ohne Preis' }, { name: 'Platzhalter', price: 'nicht abgefragt' }, { name: 'Mit Preis', price: '420 €' }] });
    expect(hotels.querySelector('.blk-place__img')).toBeNull();
    expect([...hotels.querySelectorAll('.blk-place')].map(h => h.querySelector('.blk-money')?.textContent ?? '')).toEqual(['', 'nicht abgefragt', '420 €/Nacht']);
    document.body.innerHTML = '';
    const places = mount({ kind: 'block', v: 1, rev: 1, type: 'places', items: [{ name: 'Joe', address: 'Washington Ave' }] });
    expect(places.querySelector('.blk-place--text')).not.toBeNull();
    expect(places.querySelector('.blk-place__img')).toBeNull();
  });

  it('many results come as one list: 6 first, then all of them (step 8)', () => {
    const items = Array.from({ length: 12 }, (_, i) => ({ name: `Laufschuh ${i + 1}`, shop: 'Otto', price: `${100 + i} €` }));
    const feed = mount({ kind: 'block', v: 1, rev: 1, type: 'products', items });
    expect(feed.querySelectorAll('.blk-list > .blk-prod')).toHaveLength(6);
    const all = feed.querySelector('[data-all]');
    expect(all.textContent).toBe('Alle 12 zeigen');
    all.click();
    expect(feed.querySelectorAll('.blk-prod')).toHaveLength(12);
    expect(feed.querySelector('[data-all]')).toBeNull();
    expect(document.activeElement?.dataset.open).toBe('6');
    const few = mount({ kind: 'block', v: 1, rev: 1, type: 'products', items: items.slice(0, 6) });
    expect(few.querySelectorAll('.blk-prod')).toHaveLength(6);
    expect(few.querySelector('[data-all]')).toBeNull();
  });

  it('a long list grows in steps without drawing the shown entries again (many cards, 2026-12-10)', () => {
    const items = Array.from({ length: 120 }, (_, i) => ({ name: `Schuh ${i + 1}`, shop: 'Otto', price: `${i} €` }));
    const feed = mount({ kind: 'block', v: 1, rev: 1, type: 'products', items });
    const first = feed.querySelector('.blk-prod');
    feed.querySelector('[data-all]').click();
    expect(feed.querySelectorAll('.blk-prod')).toHaveLength(54);
    expect(feed.querySelector('.blk-prod')).toBe(first); // the shown entries stay the same nodes: no flash
    expect(document.activeElement?.dataset.open).toBe('6');
    expect(feed.querySelector('[data-all]').textContent).toBe('Weitere 48 zeigen · noch 66');
    feed.querySelector('[data-all]').click();
    feed.querySelector('[data-all]').click();
    expect(feed.querySelectorAll('.blk-prod')).toHaveLength(120);
    expect(feed.querySelector('[data-all]')).toBeNull();
    expect([...feed.querySelectorAll('[data-open]')].map(b => Number(b.dataset.open))).toEqual(items.map((_, i) => i));
  });

  it('a stack draws every card of one message with its own state and buttons', () => {
    const items = n => Array.from({ length: n }, (_, i) => ({ name: `Hotel ${i + 1}`, price: `${50 + i} €` }));
    const hotels = n => ({ kind: 'block', v: 1, rev: 1, type: 'hotels', title: 'Lissabon', nights: '7 Nächte', total: n, items: items(n) });
    const stack = { kind: 'stack', v: 1, rev: 3, cards: [cardOf('weather'), hotels(8), hotels(40)] };
    const feed = mount(stack);
    const cards = feed.querySelectorAll('.blk-stack > .blk[data-block]');
    expect(cards).toHaveLength(3);
    expect([...cards].map(c => c.dataset.messageId)).toEqual(['5', '5', '5']);
    expect([...cards].map(c => c.dataset.card ?? '')).toEqual(['', '1', '2']);
    // Opening the third card's list leaves the second as it was: each card keeps its own view.
    cards[2].querySelector('[data-all]').click();
    expect(cards[2].querySelectorAll('[data-open]')).toHaveLength(40);
    expect(cards[1].querySelectorAll('[data-open]')).toHaveLength(6);
    expect(cards[1].querySelector('[data-all]').textContent).toBe('Alle 8 zeigen');
    // A redraw of the chat keeps it (the views are keyed per card).
    feed.innerHTML = blockHtml(message(stack, 5));
    expect(feed.querySelectorAll('.blk-stack > .blk')[2].querySelectorAll('[data-open]')).toHaveLength(40);
    // A broken card in a stack does not take the others with it.
    feed.innerHTML = blockHtml(message({ ...stack, cards: [{ kind: 'block', v: 9, type: 'x' }, hotels(2)] }, 5));
    expect(feed.querySelectorAll('.blk--none')).toHaveLength(1);
    expect(feed.querySelectorAll('.blk--hotels')).toHaveLength(1);
  });

  it('a parcel from any source shows carrier, number and a tracking link (step 8)', () => {
    const feed = mount({ kind: 'block', v: 1, rev: 1, type: 'parcel', carrier: 'DHL', number: '0034043416', status: 'In Zustellung', shop: 'Modehaus', progress: 0.8, url: 'https://www.dhl.de/verfolgen' });
    expect(feed.textContent).toContain('Paket von Modehaus');
    expect(feed.textContent).toContain('DHL · 0034043416');
    expect(feed.querySelector('.blk-progress').getAttribute('aria-valuenow')).toBe('80');
    const link = feed.querySelector('a.btn');
    expect(link.getAttribute('href')).toBe('https://www.dhl.de/verfolgen');
    expect(link.getAttribute('target')).toBe('_blank');
    const bare = mount({ kind: 'block', v: 1, rev: 1, type: 'parcel', carrier: 'Hermes', number: 'H1', status: 'Unterwegs' });
    const sent = acceptRequest();
    bare.querySelector('[data-say]').click();
    expect(sent.mock.calls[0][0].detail.text).toBe('Verfolg das Paket H1 bei Hermes');
    expect(dialogs()).toHaveLength(0);
    expect(input().value).toBe('');
  });

  it('a photo is painted only when all of it has arrived, and at once when it was seen before', () => {
    const box = document.createElement('div');
    document.body.append(box);
    const add = id => { box.innerHTML = `<img src="/api/attachments/${id}"><img src="/api/logos/x">`; wholePictures(box); return box.firstElementChild; };
    const image = add('slow');
    expect(image.className).toBe('is-arriving');
    expect(box.lastElementChild.className).toBe('');
    image.dispatchEvent(new Event('load'));
    expect(image.className).toBe('');
    expect(add('slow').className).toBe(''); // a redraw of the chat does not blink
    const broken = add('gone');
    broken.dispatchEvent(new Event('error'));
    expect(broken.className).toBe('');
  });

  it('a picture that cannot be loaded leaves the quiet tile of a place without one', () => {
    const feed = mount({ kind: 'block', v: 1, rev: 1, type: 'places', items: [{ name: 'Taberna', image: 'attachment:gone' }, { name: 'Museu', image: 'attachment:here' }] });
    const [gone, here] = feed.querySelectorAll('.blk-place__pic');
    gone.dispatchEvent(new Event('error'));
    const tile = feed.querySelector('.blk-place__pic');
    expect(tile.matches('span.blk-noimg[aria-hidden="true"]')).toBe(true);
    expect(tile.querySelector('svg')).not.toBeNull();
    expect(gone.isConnected).toBe(false);
    expect(here.isConnected).toBe(true); // only the broken one goes
  });

  it('a place without a known opening time says neither open nor closed', () => {
    const feed = mount({ kind: 'block', v: 1, rev: 1, type: 'places', items: [{ name: 'Taberna', address: 'Rua 1' }] });
    expect(feed.textContent).not.toMatch(/Geöffnet|Geschlossen/);
    expect(feed.textContent).not.toContain('Karte');
  });

  it('a purchase sends a separate request immediately and preserves the draft (ADR 31)', async () => {
    const feed = mount(listed());
    input().value = 'Eigener Entwurf';
    const seen = vi.fn();
    input().addEventListener('input', seen);
    input().closest('form').addEventListener('submit', seen);
    const sent = acceptRequest();
    feed.querySelector('[data-buy="1"]').click();
    expect(seen).not.toHaveBeenCalled();
    expect(sent).toHaveBeenCalledTimes(1);
    expect(sent.mock.calls[0][0].detail).toMatchObject({ text: 'Kauf Ghost 16 bei Zalando für 114,99 €', chat: 'bot:a', clientId: expect.any(String) });
    expect(input().value).toBe('Eigener Entwurf');
    expect(dialogs()).toHaveLength(0);
  });

  it('a double click on "Kaufen" sends one request; after a failure the retry keeps its key', async () => {
    const feed = mount(listed());
    let deliver;
    const sent = vi.fn(event => { event.preventDefault(); event.detail.sent = new Promise(resolve => { deliver = resolve; }); });
    window.addEventListener('orbit:card-send', sent);
    try {
      feed.querySelector('[data-buy="1"]').click();
      feed.querySelector('[data-buy="1"]').click();
      expect(sent).toHaveBeenCalledTimes(1);
      const key = sent.mock.calls[0][0].detail.clientId;
      deliver({ sent: false, clientId: key });
      await vi.waitFor(() => expect(document.querySelector('#toast[role="alert"]').textContent).toContain('nicht gesendet'));
      feed.querySelector('[data-buy="1"]').click();
      expect(sent).toHaveBeenCalledTimes(2);
      expect(sent.mock.calls[1][0].detail.clientId).toBe(key);
      deliver({ sent: true, clientId: key });
    } finally { window.removeEventListener('orbit:card-send', sent); }
  });

  it('unaccepted purchases show an error without overwriting the composer', async () => {
    const feed = mount(listed());
    input().value = 'Entwurf';
    feed.querySelector('[data-buy="1"]').click();
    await vi.waitFor(() => expect(document.querySelector('#toast[role="alert"]').textContent).toContain('nicht gesendet'));
    expect(input().value).toBe('Entwurf');
  });

  it('a flight card keeps its step and pick locally', () => {
    const feed = mount(cardOf('flights'));
    expect(feed.textContent).toContain('München → Lissabon');
    expect(input().value).toBe('');
    expect(dialogs()).toHaveLength(0);
    expect(feed.querySelector('[data-pick][aria-pressed="true"]').dataset.pick).toBe('0');
    feed.querySelector('[data-step="1"]').click();
    expect(feed.textContent).toContain('Lissabon → München');
    feed.querySelector('[data-pick="1"]').click();
    expect(feed.querySelectorAll('.blk-flight.is-picked')).toHaveLength(1);
    expect(feed.querySelector('.blk-flight.is-picked [data-pick]').dataset.pick).toBe('1');
    expect(input().value).toBe('');
    feed.querySelector('[data-book]').click();
    expect(ask().querySelectorAll('.blk-pass')).toHaveLength(2); // a ticket per leg
    expect(ask().querySelector('.blk-total').textContent).toContain('262 €'); // both legs repeat the price the card names for all of it
    const sent = acceptRequest();
    ask().querySelector('[data-act="send"]').click();
    const { text } = sent.mock.calls[0][0].detail;
    expect(text).toMatch(/TP 553[\s\S]*TP 560/);
    expect(text).toContain('Gesamt: 262 €');
    expect(text).not.toContain('524 €');
    expect(input().value).toBe('');
  });

  it('the cart +/- asks the app and changes nothing by itself', () => {
    const onAction = vi.fn();
    const card = { ...cardOf('cart'), items: cardOf('cart').items.map((p, i) => ({ ...p, id: `item-${i}` })) };
    const feed = mount(card, onAction);
    feed.querySelector('[data-q="0:1"]').click();
    expect(onAction).toHaveBeenCalledWith({ type: 'cartQty', item: 'item-0', qty: 2 });
    feed.querySelector('[data-q="1:-1"]').click();
    expect(onAction).toHaveBeenLastCalledWith({ type: 'cartQty', item: 'item-1', qty: 0 });
    expect(feed.querySelector('output').textContent).toBe('1');
  });

  it('minus at quantity 1 asks for quantity 0, which removes the item', () => {
    const onAction = vi.fn();
    const base = cardOf('cart');
    const card = { ...base, items: base.items.map((p, i) => ({ ...p, id: `item-${i}`, qty: 1 })) };
    const feed = mount(card, onAction);
    feed.querySelector('[data-q="0:-1"]').click();
    expect(onAction).toHaveBeenCalledWith({ type: 'cartQty', item: 'item-0', qty: 0 });
  });

  it('an order block draws the delivery bar only with progress or a carrier', () => {
    const base = { kind: 'block', v: 1, rev: 1, type: 'order', shop: 'Otto', domain: 'otto.de', color: '#d6001c', items: 'Kabel' };
    const waiting = mount({ ...base, status: 'Wartet auf Erlauben' });
    expect(waiting.querySelector('.blk-progress')).toBeNull();
    expect(waiting.textContent).not.toContain('Bestellung ');
    const sent = mount({ ...base, status: 'Unterwegs', progress: 0.65, carrier: 'DHL', no: 'A-1' });
    expect(sent.querySelector('.blk-progress')).not.toBeNull();
    expect(sent.textContent).toContain('Bestellung A-1');
  });

  it('works without an onAction', () => {
    const feed = mount(cardOf('cart'));
    expect(() => feed.querySelector('[data-q="0:1"]').click()).not.toThrow();
  });

  it('the table card sends people, time and wish at once and never changes the draft', async () => {
    const feed = mount(cardOf('table'));
    input().value = 'Mein Entwurf';
    feed.querySelector('[data-people="1"]').click();
    const field = feed.querySelector('.blk-note__in');
    field.value = 'Fensterplatz';
    field.dispatchEvent(new Event('input', { bubbles: true }));
    const sent = acceptRequest();
    feed.querySelector('[data-reserve]').click();
    expect(sent.mock.calls[0][0].detail).toMatchObject({ text: 'Reservier einen Tisch für 3 im Taberna Sal Grosso, Mi., 9. Dez. · 19:00. Wunsch: Fensterplatz', chat: 'bot:a' });
    expect(dialogs()).toHaveLength(0);
    expect(input().value).toBe('Mein Entwurf');
  });

  it('a booking sheet keeps the wish after a failure, retries with the same key and closes once it is sent', async () => {
    const feed = mount(cardOf('flights'));
    input().value = 'Mein Entwurf';
    feed.querySelector('[data-step="1"]').click();
    feed.querySelector('[data-book]').click();
    const wish = ask().querySelector('.blk-ask__wish input'), send = ask().querySelector('[data-act="send"]');
    wish.value = 'Fensterplatz';
    send.click();
    await vi.waitFor(() => expect(ask().querySelector('[role="alert"]').textContent).toContain('nicht gesendet'));
    expect(wish.value).toBe('Fensterplatz');
    // The chat takes it, but the sheet stays open until the server has it; a failure keeps it open with the error.
    let deliver;
    const accepted = vi.fn(event => { event.preventDefault(); event.detail.sent = new Promise(resolve => { deliver = resolve; }); });
    window.addEventListener('orbit:card-send', accepted, { once: true });
    send.click();
    expect(accepted.mock.calls[0][0].detail).toMatchObject({ text: expect.stringMatching(/^Bitte buch für [\s\S]*\nWunsch: Fensterplatz$/), chat: 'bot:a', clientId: expect.any(String) });
    expect(send.getAttribute('aria-disabled')).toBe('true');
    send.click(); // a second click while it is on its way sends nothing
    expect(accepted).toHaveBeenCalledTimes(1);
    const key = accepted.mock.calls[0][0].detail.clientId;
    deliver({ sent: false, clientId: key });
    await vi.waitFor(() => expect(send.hasAttribute('aria-disabled')).toBe(false));
    expect(ask()).not.toBeNull();
    const retried = vi.fn(event => { event.preventDefault(); event.detail.sent = Promise.resolve({ sent: true, clientId: event.detail.clientId }); });
    window.addEventListener('orbit:card-send', retried, { once: true });
    send.click();
    expect(retried.mock.calls[0][0].detail.clientId).toBe(key); // the same request again: the same key, no duplicate
    await vi.waitFor(() => expect(ask()).toBeNull(), { timeout: 3000 });
    expect(input().value).toBe('Mein Entwurf');
  });

  it('a request and a purchase keep the chat the card was used in, even when another chat opens while a dialog is open', async () => {
    const feed = mount(cardOf('places'));
    const requests = [];
    // The chat as chat.js answers: it takes only a request of the chat that is open now.
    let open = 'bot:a';
    const chat = event => {
      requests.push(event.detail);
      if (event.detail.chat === open) event.preventDefault(); else event.detail.moved = true;
    };
    window.addEventListener('orbit:card-send', chat);
    try {
      feed.querySelector('[data-open="0"]').click();
      // ⌘K opens another chat: the column is reused for it.
      feed.dataset.chatKey = 'bot:b'; open = 'bot:b';
      dialogs()[0].querySelector('[data-act="table"]').click();
      const send = () => ask().querySelector('[data-act="send"]').click();
      send();
      expect(requests.at(-1).chat).toBe('bot:a');
      expect(ask()).not.toBeNull();
      await vi.waitFor(() => expect(ask().querySelector('[role="alert"]').textContent).toContain('anderen Chat'));
      // Back in the first chat the same dialog sends.
      open = 'bot:a';
      send();
      expect(requests.at(-1).chat).toBe('bot:a');
      await vi.waitFor(() => expect(ask()).toBeNull(), { timeout: 3000 });
      // Buy from a product page sends at once; it, too, goes only to the chat of its card.
      document.body.innerHTML = '';
      const shop = mount(cardOf('products'));
      shop.querySelector('[data-open="0"]').click();
      shop.dataset.chatKey = 'bot:b'; open = 'bot:b';
      dialogs()[0].querySelector('[data-act="buy"]').click();
      expect(requests.at(-1)).toMatchObject({ chat: 'bot:a', moved: true });
      await vi.waitFor(() => expect(document.querySelector('#toast').textContent).toContain('anderen Chat'));
    } finally { window.removeEventListener('orbit:card-send', chat); }
  });

  it('closing a booking sheet sends nothing and leaves the composer untouched', () => {
    const feed = mount(cardOf('flights'));
    input().value = 'Mein Entwurf';
    const request = vi.fn();
    window.addEventListener('orbit:card-send', request);
    try {
      feed.querySelector('[data-step="1"]').click();
      feed.querySelector('[data-book]').click();
      ask().querySelector('[data-close]').click();
      expect(ask()).toBeNull();
      expect(request).not.toHaveBeenCalled();
      expect(input().value).toBe('Mein Entwurf');
    } finally { window.removeEventListener('orbit:card-send', request); }
  });

  it('a request shows a ring, then a tick, also on the button of a card drawn anew meanwhile, and the focus stays', async () => {
    const card = listed(), feed = mount(card);
    let arrived;
    const request = vi.fn(event => { event.preventDefault(); event.detail.sent = new Promise(resolve => { arrived = resolve; }); });
    window.addEventListener('orbit:card-send', request);
    vi.useFakeTimers({ toFake: ['setTimeout'] });
    try {
      const buy = () => feed.querySelector('[data-buy="0"]'), words = buy().textContent;
      buy().focus(); buy().click();
      expect(buy().getAttribute('aria-disabled')).toBe('true');
      expect(document.activeElement).toBe(buy());
      feed.innerHTML = blockHtml(message(card, 5)); hydrate(feed); // the sent message draws the chat anew
      expect(buy().getAttribute('aria-disabled')).toBe('true');
      buy().click();
      arrived({ sent: true });
      await vi.waitFor(() => expect(buy().textContent).toBe('Gesendet'));
      buy().click();
      expect(request).toHaveBeenCalledTimes(1);
      vi.advanceTimersByTime(1700);
      expect(buy().textContent).toBe(words);
      expect(buy().hasAttribute('aria-disabled')).toBe(false);
    } finally { vi.useRealTimers(); window.removeEventListener('orbit:card-send', request); }
  });

  it('one person is the fewest: the focus goes on from the minus that turned itself off', () => {
    const feed = mount({ kind: 'block', v: 1, rev: 1, type: 'table', place: 'Dukatz', when: 'Sa., 12.12. · 20:00', people: 2 });
    feed.querySelector('[data-people="-1"]').focus();
    feed.querySelector('[data-people="-1"]').click();
    expect(feed.querySelector('output').textContent).toBe('1');
    expect(document.activeElement).toBe(feed.querySelector('[data-people="1"]'));
  });

  it('day and time of a table and the stops of a flight are read from free words', () => {
    for (const [text, day, time] of [['Mi., 9. Dez. · 19:00', 'Mi., 9. Dez.', '19:00'], ['Fr., 12.12. · 20:00', 'Fr., 12.12.', '20:00'], ['Sat 19:30', 'Sat', '19:30'], ['Samstag um 19.30 Uhr', 'Samstag', '19.30 Uhr'],
      ['Fri, Dec 12 at 7:30 PM', 'Fri, Dec 12', '7:30 PM'], ['morgen, 18:00–20:00', 'morgen', '18:00–20:00'], ['Fr., 12.12.', 'Fr., 12.12.', ''], ['heute Abend', 'heute Abend', '']]) expect(whenOf(text), text).toEqual({ day, time });
    for (const [text, count, via] of [['Direkt', 0, ''], ['Nonstop', 0, ''], ['', 0, ''], ['1 Stopp (Amsterdam)', 1, 'Amsterdam'], ['1 Stopp Madrid', 1, 'Madrid'], ['2 Stopps in Madrid, Lissabon', 2, 'Madrid, Lissabon'], ['1 stop via London', 1, 'London'], ['2 Stopps', 2, ''], ['Zwischenstopp in Madrid', 1, '']]) expect(stopsOf(text), text).toMatchObject({ count, via });
  });

  it('a button of a card that is no longer known does nothing', () => {
    const feed = mount(listed());
    wire(feed, () => null);
    expect(() => feed.querySelector('[data-buy="0"]').click()).not.toThrow();
  });

  it('sends the purchase request from the product page and closes it', () => {
    const feed = mount(cardOf('products'));
    feed.querySelector('[data-open="0"]').click();
    const dialog = dialogs()[0];
    expect(dialog).not.toBeUndefined();
    expect(dialog.querySelector('a[href]')).toBeNull();
    const sent = acceptRequest();
    dialog.querySelector('[data-act="buy"]').click();
    expect(dialogs()).toHaveLength(0);
    expect(sent.mock.calls[0][0].detail.text).toBe('Kauf Gel-Nimbus 26 bei Otto für 109,95 €');
    expect(input().value).toBe('');
  });

  it('draws the seller of the product page as a safe link', () => {
    const card = { kind: 'block', v: 1, rev: 1, type: 'products', items: [{ name: 'A', shop: 'Otto', price: '1 €', image: 'attachment:x', url: 'https://otto.example/a' }] };
    const feed = mount(card);
    feed.querySelector('[data-open="0"]').click();
    const link = document.querySelector('.blk-dialog a[href]');
    expect(link.href).toBe('https://otto.example/a');
    expect(link.rel).toBe('noopener noreferrer');
    expect(link.target).toBe('_blank');
  });

  it('a card that starts on its page opens it once, in the gallery only', () => {
    const base = cardOf('hotels');
    const card = { ...base, view: { page: 0 } };
    const draw = () => {
      document.body.innerHTML = '<textarea id="chatInput"></textarea><div id="feed"></div>';
      const feed = document.getElementById('feed');
      feed.innerHTML = blockHtml(message(card, 5));
      hydrate(feed, () => card);
    };
    draw();
    expect(dialogs(), 'the real app never opens a page by itself').toHaveLength(0);
    forgetViews();
    const url = location.href;
    history.replaceState(null, '', '/?s=gallery');
    try {
      draw();
      expect(dialogs()).toHaveLength(1);
      document.querySelector('.modal:not([inert]) .blk-dialog [data-close]').click();
      hydrate(document.getElementById('feed'), () => card);
      expect(dialogs()).toHaveLength(0);
    } finally { history.replaceState(null, '', url); }
  });

  it('a new rev starts the view over, so an old pick cannot point past a shorter list', () => {
    const card = cardOf('flights');
    const feed = mount(card);
    feed.querySelector('[data-step="1"]').click();
    expect(feed.textContent).toContain('Lissabon → München');
    const shorter = { ...card, rev: 2, legs: [card.legs[0]] };
    feed.innerHTML = blockHtml(message(shorter, 5));
    expect(feed.textContent).toContain('München → Lissabon');
    expect(feed.textContent).not.toContain('Diese Karte lässt sich nicht anzeigen');
  });

  it('the typed table note survives a redraw of the chat', () => {
    const card = cardOf('table');
    const feed = mount(card);
    const field = feed.querySelector('.blk-note__in');
    field.value = 'Fensterplatz';
    field.dispatchEvent(new Event('input', { bubbles: true }));
    feed.innerHTML = blockHtml(message(card, 5));
    expect(feed.querySelector('.blk-note__in').value).toBe('Fensterplatz');
  });

  it('the table note carries a data-keep key, so the chat refocuses it after a redraw', () => {
    const feed = mount(cardOf('table'));
    expect(feed.querySelector('.blk-note__in').dataset.keep).toBe('note:5');
  });

  it('"Tisch anfragen" uses the held wish even when a redraw left the field empty', () => {
    const card = cardOf('table');
    const feed = mount(card);
    const field = feed.querySelector('.blk-note__in');
    field.value = 'Fensterplatz';
    field.dispatchEvent(new Event('input', { bubbles: true }));
    feed.querySelector('.blk-note__in').value = '';
    const sent = acceptRequest();
    feed.querySelector('[data-reserve]').click();
    expect(sent.mock.calls[0][0].detail.text).toContain('Wunsch: Fensterplatz');
    expect(input().value).toBe('');
  });
});

describe('block cards: layout', () => {
  it('a table with long cells grows up to the chat column, a short one keeps the card width', async () => {
    const { default: css } = await import('../../../crates/server/assets/core/blocks.css?raw');
    const sheet = document.createElement('style');
    sheet.textContent = css;
    document.head.append(sheet);
    try {
      const long = 'Haferflocken, Milch, Bananen, Zimt, Walnüsse, Honig und eine Prise Salz für das Frühstück';
      const grid = rows => blockHtml(message({ kind: 'block', v: 1, type: 'grid', columns: ['Tag', 'Gericht', 'Zutaten'], rows }));
      document.body.innerHTML = `<div id="col" style="width: 960px">${grid([['Mo', 'Porridge', long], ['Di', 'Linsensuppe', long]])}${grid([['Mo', 'Porridge', 'Hafer']])}</div>`;
      const [wide, short] = document.querySelectorAll('.blk--grid');
      expect(wide.getBoundingClientRect().width).toBeGreaterThan(600);
      expect(wide.getBoundingClientRect().width).toBeLessThanOrEqual(960);
      expect(short.getBoundingClientRect().width).toBe(560); // the one card width (--bubble; 560 without the chat view)
    } finally { sheet.remove(); }
  });

  const withBlocksCss = async run => {
    const { default: css } = await import('../../../crates/server/assets/core/blocks.css?raw');
    const sheet = document.createElement('style');
    sheet.textContent = css;
    document.head.append(sheet);
    try { await run(); } finally { sheet.remove(); }
  };

  const today = () => { const d = new Date(); return new Date(Date.UTC(d.getFullYear(), d.getMonth(), d.getDate())); };
  const dayAt = days => new Date(today().getTime() + days * 864e5).toISOString().slice(0, 10);
  const calendar = (items, extra = {}) => ({ kind: 'block', v: 1, rev: 1, type: 'calendar', items, ...extra });
  const old = (day, ...titles) => calendar(titles.map(title => ({ from: 'ganztags', title, color: '#ab74e0' })), { day, sub: `${titles.length} Termine` });
  const texts = (selector, root = document) => [...root.querySelectorAll(selector)].map(el => el.textContent.trim());
  /** The card in the page, wired like the chat does it. */
  const live = card => {
    document.body.innerHTML = `<div id="chat">${blockHtml(message(card))}</div>`;
    hydrate(document.body);
    wire(document.getElementById('chat'), () => card);
    return selector => document.querySelector(selector).click();
  };

  it('the dates follow the language of the card, not the one the page started in', () => {
    const card = calendar([{ date: '2026-12-28', title: 'Dentist' }, { date: '2027-01-03', title: 'Party' }]);
    try {
      for (const [language, span, day] of [['en', /28 December – 3 January/, 'Mon'], ['de', /28\. Dezember – 3\. Januar/, 'Mo'], ['en', /28 December – 3 January/, 'Mon']]) {
        speak(language);
        document.body.innerHTML = blockHtml(message(card));
        expect(document.body.textContent).toMatch(span);
        expect(document.body.textContent).toContain(day);
      }
    } finally { speak(null); }
  });

  it('"ganztägig" stays clear of the title, and all titles of a day start in one line', () => withBlocksCss(() => {
    document.body.innerHTML = `<div style="width: 440px; font: 14px -apple-system, system-ui, sans-serif">${blockHtml(message(calendar([{ date: dayAt(1), from: '07:30', title: 'Bus' }, { date: dayAt(1), title: 'Präsentation' }])))}</div>`;
    const rows = [...document.querySelectorAll('.blk-event')];
    expect(texts('.blk-event b')).toEqual(['Präsentation', 'Bus']);
    // The text itself, not its grid cell: an overflowing word sticks out of a cell that keeps its width.
    const range = document.createRange();
    range.selectNodeContents(rows[0].querySelector('.blk-event__time'));
    const title = rows[0].querySelector('b').getBoundingClientRect();
    expect(range.getBoundingClientRect().right).toBeLessThanOrEqual(title.left);
    expect(rows[1].querySelector('b').getBoundingClientRect().left).toBe(title.left);
  }));

  it('one day has its leaf and list, no pages; only whole days need no column for times', () => {
    document.body.innerHTML = blockHtml(message(calendar([{ date: dayAt(1), from: '07:30', to: '07:30', title: 'Blumen' }, { date: dayAt(1), from: '09:00', to: '10:00', title: 'Mathe' }], { free: 'Frei ab 10:00' })));
    expect(texts('.blk-event__time')).toEqual(['07:30', '09:0010:00']); // a reminder with to equal to from shows its time once
    expect(texts('.blk-who b')[1]).toBe('Morgen');
    expect(texts('.blk-leaf b')).toEqual([String(Number(dayAt(1).slice(8)))]);
    expect(document.querySelector('.blk-who .blk-sub').textContent).toContain('Frei ab 10:00');
    expect(document.querySelector('.blk-cal__grid')).toBeNull();
    document.body.innerHTML = blockHtml(message(calendar([{ date: dayAt(1), title: 'Schulaufgabe' }])));
    expect(document.querySelector('.blk-event__time')).toBeNull();
  });

  it('a card per day (as Orbis sent them until 2026-12-21) is one card with a page per week, the latest first', () => {
    const cards = [old('Fr., 18. Dez.', 'Chorprobe'), old('Mi., 16. Dez.', 'Training'), old('Fr., 11. Dez.', 'Elternabend', 'Kinoabend'), old('Do., 10. Dez.', 'Präsentation'), old('Di., 8. Dez.', 'Werkstatt')];
    const stack = { kind: 'stack', v: 1, rev: 5, cards };
    expect(blockParts({ id: 9, card: stack })).toHaveLength(1);
    const [one, ...gone] = joinCalendars(cards);
    expect(gone).toEqual([null, null, null, null]);
    expect(one.items.map(e => e.date.slice(5))).toEqual(['12-18', '12-16', '12-11', '12-11', '12-10', '12-08']);
    const click = live(stack);
    expect(document.querySelectorAll('.blk')).toHaveLength(1);
    click('[data-way="chevl"]');
    const page = () => texts('.blk-cal__pages:not(.is-leaving) > .blk-cal__page:first-child .blk-event__box b');
    expect(page()).toEqual(['Werkstatt', 'Präsentation', 'Elternabend', 'Kinoabend']);
    expect(document.querySelector('.blk-pages__count').textContent).toBe('1/2');
    click('[data-way="chevr"]');
    expect(page()).toEqual(['Training', 'Chorprobe']);
  });

  it('joined calendars leave the other cards of the message where they are, keep the texts under them and count an event once', () => {
    const exam = { date: dayAt(1), title: 'Mathe' }, map = { kind: 'block', v: 1, rev: 1, type: 'map', title: 'Schule', items: [] };
    const [first, second, third] = joinCalendars([calendar([exam], { afterText: 'Viel Erfolg' }), map, calendar([exam, { date: dayAt(2), title: 'Bio' }], { rev: 3, afterText: 'Bis dann' })]);
    expect(first.items.map(e => e.title)).toEqual(['Mathe', 'Bio']);
    expect(first).toMatchObject({ rev: 4, afterText: 'Viel Erfolg\n\nBis dann' });
    expect(second).toBe(map);
    expect(third).toBeNull();
    // A day without a date cannot go into a week: it stays a card of its own.
    expect(joinCalendars([old('Morgen', 'A'), old('Heute', 'B')]).map(c => c.label)).toEqual(['Morgen', 'Heute']);
  });

  it('few weeks are a page each, many are a page per month; the card opens at the next appointment', () => {
    const on = date => ({ date });
    expect(pagesOf([on('2026-12-08'), on('2026-12-18')])).toEqual([{ first: '2026-12-07', last: '2026-12-13', month: false }, { first: '2026-12-14', last: '2026-12-20', month: false }]);
    expect(pagesOf(['2026-12-01', '2026-12-08', '2026-12-15', '2026-12-22', '2027-02-01'].map(on))).toEqual([{ first: '2026-12-01', last: '2026-12-31', month: true }, { first: '2027-02-01', last: '2027-02-28', month: true }]);
    live(calendar([{ date: dayAt(-8), title: 'Vorbei' }, { date: dayAt(7), title: 'Kommt' }]));
    expect(texts('.blk-event__box b')).toEqual(['Kommt']);
    expect(document.querySelector('.blk-pages__count').textContent).toBe('2/2');
  });

  it('a tap on a day shows only that day, a second tap the whole page again; a long page opens on request', () => {
    const monday = dayAt(7 - ((today().getUTCDay() + 6) % 7)), next = days => new Date(Date.parse(monday) + days * 864e5).toISOString().slice(0, 10);
    const click = live(calendar([...Array.from({ length: 11 }, (_, i) => ({ date: monday, from: `${String(i + 8).padStart(2, '0')}:00`, title: `T${i}` })), { date: next(2), title: 'Allein' }, { date: next(3), until: next(9), title: 'Ferien' }]));
    const shown = () => texts('.blk-cal__days .blk-event__box:not(.is-leaving) b').length;
    expect(shown()).toBe(8);
    click('[data-rows]');
    expect(shown()).toBe(13);
    click(`[data-day="${next(2)}"]`);
    expect(shown()).toBe(1);
    expect(document.querySelector('[aria-pressed="true"]').dataset.day).toBe(next(2));
    click(`[data-day="${next(2)}"]`);
    expect(shown()).toBe(13);
    // Thursday to Sunday, one band that goes on in the next week.
    const band = document.querySelectorAll('.blk-cal__band');
    expect(band).toHaveLength(1);
    expect(band[0].className).toContain('goes-on');
    expect(document.querySelectorAll('.in-band')).toHaveLength(4);
  });

  it('holidays that go on in a later week are listed there too, under the first day of the page', () => {
    const monday = dayAt(7 - ((today().getUTCDay() + 6) % 7)), next = days => new Date(Date.parse(monday) + days * 864e5).toISOString().slice(0, 10);
    const click = live(calendar([{ date: next(3), until: next(9), title: 'Ferien' }, { date: next(8), title: 'Zahnarzt' }]));
    expect(texts('.blk-event__box b')).toEqual(['Ferien']);
    click('[data-way="chevr"]');
    const page = document.querySelector('.blk-cal__pages:not(.is-leaving) > .blk-cal__page:first-child');
    expect(texts('.blk-event__box b', page)).toEqual(['Ferien', 'Zahnarzt']);
    expect(page.querySelector('.has-events').dataset.day).toBe(next(7));
    expect(page.querySelector('.blk-cal__band').className).toContain('is-from-before');
  });

  it('a long page starts at the next appointment, and the arrow keeps the keyboard focus', () => {
    const iso = today().toISOString().slice(0, 8), last = new Date(Date.UTC(today().getUTCFullYear(), today().getUTCMonth() + 1, 0)).getUTCDate(), now = Number(dayAt(0).slice(8));
    const month = Array.from({ length: last }, (_, i) => ({ date: `${iso}${String(i + 1).padStart(2, '0')}`, title: `T${i + 1}` }));
    const click = live(calendar([...month, { date: dayAt(70), title: 'Später' }, { date: dayAt(105), title: 'Noch später' }]));
    expect(texts('.blk-event__box b')).toEqual(month.slice(Math.min(now - 1, last - 8), Math.min(now - 1, last - 8) + 8).map(e => e.title));
    document.querySelector('[data-way="chevr"]').focus();
    click('[data-way="chevr"]');
    expect(document.activeElement.dataset.way).toBe('chevr');
  });

  it('old times stay readable and in order; an old day without appointments keeps its name', () => {
    const item = (from, title) => ({ from, title });
    document.body.innerHTML = blockHtml(message({ kind: 'block', v: 1, rev: 1, type: 'calendar', day: 'Fr., 18. Dez.', items: [item('10:00', 'B'), item('8 Uhr', 'A'), item('ab 14:00', 'C')] }));
    expect(texts('.blk-event')).toEqual(['08:00A', '10:00B', 'ab 14:00C']);
    document.body.innerHTML = blockHtml(message({ kind: 'block', v: 1, rev: 1, type: 'calendar', day: 'Mi., 9. Dez.', free: 'Ganzer Tag frei', items: [] }));
    expect(texts('.blk-who')[0]).toBe('Mi., 9. Dez.Ganzer Tag frei');
  });

  it('reads the date of an old card from its day and weekday', () => {
    const on = text => dateOf(text, '2026-12-21');
    expect(on('Fr., 18. Dez.')).toBe('2026-12-18');
    expect(on('Morgen, Mi. 9. Dez.')).toBe('2026-12-09');
    expect(on('Mittwoch, 6. Januar')).toBe('2027-01-06');
    expect(on('So 2026-12-20')).toBe('2026-12-20');
    expect(on('Fr., 18.12.')).toBe('2026-12-18');
    expect(on('Fri, Dec 18')).toBe('2026-12-18');
    for (const text of ['Morgen', 'Heute ab 15:30', 'Dezember 2026', 'Beispieltag', '<b>']) expect(on(text), text).toBe('');
  });
});
