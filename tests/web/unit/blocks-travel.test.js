import { afterEach, describe, expect, it, vi } from 'vitest';
import { blockHtml, forgetViews, hydrate, wire } from '../../../crates/server/assets/core/blocks.js';
import { badgesOf } from '../../../crates/server/assets/core/blocks-flights.js';
import { askTable } from '../../../crates/server/assets/core/blocks-travel.js';
import { ask } from '../../../crates/server/assets/core/blocks.js';

// The travel cards; the map itself is tested in map-view.test.js.
const message = (card, id = 1) => ({ id, role: 'bot', text: 'Fallback', card });
const block = (type, extra) => ({ kind: 'block', v: 1, rev: 1, type, ...extra });
// These cards are about photos that exist, and no server serves them here: its 404 must not turn them into the tile of a
// broken picture (blocks.test.js checks that one).
window.addEventListener('error', event => { if (event.target instanceof HTMLImageElement) delete event.target.dataset.else; }, true);
const ALFAMA = [{ name: 'Antú Alfama', lat: 38.7118, lon: -9.1303, note: 'Essen' }, { name: 'Museu do Fado', lat: 38.7109, lon: -9.1289 }];

afterEach(() => {
  document.querySelector('.modal.open:not([inert]) [data-close]')?.click();
  forgetViews(); document.body.innerHTML = '';
});

function mount(card, id = 1) {
  const feed = document.createElement('div');
  document.body.append(feed);
  feed.innerHTML = blockHtml(message(card, id));
  hydrate(feed);
  wire(feed, () => card);
  return feed;
}

describe('a table', () => {
  it('the mark moves with the choice; another day keeps the time and brings its own hours', () => {
    const p = { name: 'Café Luitpold', kind: 'Café', address: 'Brienner Straße 11', opening_hours: 'Mo-Fr 08:00-18:00; Sa 10:00-22:00' };
    askTable(p, spec => ask(spec, document.body, 'x'), new Date(2026, 11, 21, 7)); // a Monday
    const root = document.querySelector('.modal.open .blk-ask'), on = name => root.querySelector(`[data-${name}][aria-checked="true"]`);
    const hours = () => [...root.querySelectorAll('[data-time]')].map(b => Number(b.dataset.time) / 60), first = root.querySelector('[data-time]');
    const under = name => { const sign = on(name).parentElement.querySelector('.blk-slots__on'); return [sign.style.left, sign.style.width]; };
    expect([hours()[0], hours().at(-1), on('time').dataset.time]).toEqual([8, 17, '900']);
    root.querySelector('[data-day="2"]').click();
    expect(root.querySelector('[data-time]')).toBe(first); // the same hours on Wednesday: the row stays as it is
    expect(under('day')).toEqual([`${on('day').offsetLeft}px`, `${on('day').offsetWidth}px`]);
    root.querySelector('[data-day="5"]').click();
    expect([hours()[0], hours().at(-1), on('time').dataset.time]).toEqual([10, 21, '900']);
    expect(root.querySelectorAll('[aria-checked="true"]')).toHaveLength(2);
    expect(under('time')).toEqual([`${on('time').offsetLeft}px`, `${on('time').offsetWidth}px`]);
    expect(root.textContent).not.toMatch(/Bezahlt wird/);
  });

  it('a holiday is closed or has its own hours, as on the card', () => {
    const open = (opening_hours, countrycode = 'DE') => {
      askTable({ name: 'X', countrycode, opening_hours }, spec => ask(spec, document.body, 'x'), new Date(2026, 11, 31, 12), new Date(2027, 0, 1));
      return document.querySelector('.modal.open:not([inert]) .blk-ask');
    };
    const close = () => { document.querySelector('.modal.open:not([inert]) [data-close]').click(); };
    const chosen = root => root.querySelector('[data-day][aria-checked="true"]').dataset.day;
    let root = open('Mo-Su 10:00-23:00; PH off');
    expect([root.querySelector('[data-day="1"]').disabled, chosen(root)]).toEqual([true, '0']);
    close();
    root = open('Mo-Su 10:00-23:00; PH 12:00-14:00');
    expect(chosen(root)).toBe('1');
    expect([...root.querySelectorAll('[data-time]')].map(b => Number(b.dataset.time))).toEqual([720, 750, 780]);
    close();
    root = open('Mo-Su 10:00-23:00; PH off', 'AT'); // Austria's holidays are not known here
    expect([root.querySelector('[data-day="1"]').disabled, chosen(root)]).toEqual([false, '1']);
  });
});

describe('a place that is closed for good', () => {
  it('says so and offers no table', () => {
    const place = (name, opening_hours) => ({ name, address: 'Seeweg 1', kind: 'Café', table: true, opening_hours });
    const open = item => { mount(block('places', { items: [item] })).querySelector('[data-open="0"]').click(); return document.querySelector('.modal.open'); };
    const shut = open(place('Zu', 'Mo-Su off'));
    expect(shut.querySelector('.blk-week').textContent).toContain('Geschlossen');
    expect(shut.querySelector('[data-act="table"]')).toBeNull();
  });

  it('offers no table either when all the days ahead are closed by date', () => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date(2027, 0, 2, 12));
    try {
      const item = { name: 'Winterpause', address: 'Seeweg 1', kind: 'Café', table: true, opening_hours: 'Mo-Su 10:00-23:00; Jan 1-31 off' };
      mount(block('places', { items: [item] })).querySelector('[data-open="0"]').click();
      const page = document.querySelector('.modal.open');
      expect(page.querySelector('.blk-week')).not.toBeNull();
      expect(page.querySelector('[data-act="table"]')).toBeNull();
    } finally { vi.useRealTimers(); }
  });
});

describe('flight choices', () => {
  const row = (no, price, dur = '3 h') => ({ no, airline: 'TAP', code: 'TAP', dep: '10:00', arr: '13:00', price, dur });
  const flights = (out, back, total = '262 €') => block('flights', { pax: '1', cls: 'Economy', total, legs: [
    { route: 'A → B', date: '15. Jan.', rows: out }, ...(back ? [{ route: 'B → A', date: '22. Jan.', rows: back }] : []),
  ] });
  /** The message the booking sheet sends. */
  const request = () => {
    let text = '';
    const take = event => { event.preventDefault(); text = event.detail.text; };
    window.addEventListener('orbit:card-send', take, { once: true });
    document.querySelector('.modal.open:not([inert]) .blk-ask [data-act="send"]').click();
    return text;
  };

  it('adds the picked fares of both ways, in the order the Orbi gave', () => {
    const feed = mount(flights([row('A1', '131 €'), row('A2', '€99.90', '2h 45m'), row('A3', 'ab 10 €', '45 min'), row('A4', '0 €')], [row('B1', '131 €'), row('B2', '95,10 €')]));
    const click = selector => feed.querySelector(selector).click();
    click('[data-pick="1"]');
    expect([...feed.querySelectorAll('[data-pick]')].map(b => b.dataset.pick)).toEqual(['0', '1', '2', '3']);
    expect(feed.querySelector('[role="tab"]')).toBe(null);
    expect(feed.querySelector('.blk-flight__summary').textContent).toContain('230,90 €');
    click('[data-step="1"]');
    click('[data-pick="1"]');
    expect(feed.querySelector('.is-picked').textContent).toContain('95,10 €');
    expect(feed.querySelector('.blk-flight__summary').textContent).toContain('195 €');
    click('[data-step="0"]');
    expect(feed.querySelector('.blk-flight__summary').textContent).toContain('195 €');
    click('[data-step="1"]');
    click('[data-book]');
    const text = request();
    expect(text).toMatch(/A → B · 15\. Jan\. · A2 · 10:00–13:00 · Economy · €99\.90\nB → A · 22\. Jan\. · B2 · .*95,10 €\nGesamt: 195 €$/);
    expect(text).not.toContain('262 €');
  });

  it('writes a fare like the total under it, other words stay', () => {
    const row = (price, no) => ({ airline: 'TAP', code: 'TAP', dep: '12:50', arr: '15:20', dur: '3 h', stops: 'Direkt', price, no });
    const feed = mount(block('flights', { pax: '1 Erwachsener', legs: [{ route: 'MUC → LIS', date: 'Fr.', rows: [row('EUR 1,318.50', 'A'), row('€262', 'B'), row('ab 90 €', 'C')] }] }));
    expect([...feed.querySelectorAll('.blk-flight__price')].map(el => el.textContent)).toEqual(['1.318,50 €', '262 €', 'ab 90 €']);
    expect(feed.querySelector('[data-roll="total"]').textContent).toBe('1.318,50 €');
  });

  it('quotes only the selected supplement', () => {
    const feed = mount(flights([row('A', '262 €')], [row('B', '0 €'), row('C', '+25 €'), row('D', '+15 €')]));
    feed.querySelector('[data-step="1"]').click();
    feed.querySelector('[data-pick="2"]').click();
    expect(feed.querySelector('[data-pick][aria-pressed="true"]').textContent).toContain('+15 €');
    feed.querySelector('[data-book]').click();
    const text = request();
    expect(text).toContain('Gesamt: 277 €');
    expect(text).not.toContain('+25 €');
  });

  describe('badges', () => {
    const F = (price, dur, stops = 'Direkt') => ({ ...row('X', price, dur), stops });
    const badges = (rows, back, step = 0) => { const found = badgesOf(flights(rows, back), step); return rows.length ? (step ? back : rows).map((_, i) => found.get(i) || '') : []; };
    // Real answers of the Orbis (2026-12): what the card has to make of them.
    it.each([
      ['three that differ', [F('262 €', '3 h 25 min'), F('262 €', '3 h 45 min'), F('271 €', '3 h 20 min'), F('299 €', '3 h 30 min'), F('209 €', '8 h 40 min', '1 Stopp (Amsterdam)')], ['best', '', 'fast', '', 'cheap']],
      ['the recommended one is the cheapest as well', [F('3.699 €', '14 h', '1 Stopp'), F('4.183 €', '13 h 45 min', '1 Stopp'), F('4.220 €', '12 h 50 min', '1 Stopp'), F('3.754 €', '24 h 35 min', '1 Stopp')], ['best', '', 'fast', '']],
      ['it is the fastest as well', [F('893 €', '14 h 45 min', '1 Stopp'), F('981 €', '19 h 40 min', '1 Stopp'), F('783 €', '30 h 35 min', '1 Stopp'), F('765 €', '31 h 35 min', '2 Stopps')], ['best', '', '', 'cheap']],
      ['one beats all', [F('7.040 €', '11 h 05 min'), F('7.045 €', '15 h 34 min', '1 Stopp'), F('7.066 €', '12 h 40 min', '1 Stopp')], ['best', '', '']],
      ['the Orbi put a bad one first', [F('99 €', '31 h', '2 Stopps'), F('140 €', '2 h 30 min')], ['cheap', 'best']],
      ['an evening flight the user asked for', [F('300 €', '2 h 30 min'), F('240 €', '2 h 30 min')], ['best', 'cheap']],
      ['nothing is cheaper or faster', [F('249 €', '3 h'), F('249 €', '3 h'), F('249 €', '3 h')], ['best', '', '']],
      ['two at the lowest price: the faster one', [F('262 €', '3 h'), F('240 €', '5 h'), F('240 €', '4 h')], ['best', '', 'cheap']],
      ['a price nobody can compare', [F('131 €', '3 h'), F('ab 10 €', '45 min')], ['best', 'fast']],
      ['two currencies', [F('131 €', '3 h'), F('$99', '3 h')], ['best', '']],
      ['a time nobody can read', [F('131 €', '3 h'), F('99 €', 'lang')], ['best', 'cheap']],
      ['a single flight', [F('131 €', '3 h')], ['']],
    ])('%s', (_, rows, expected) => {
      expect(badges(rows)).toEqual(expected);
      expect(new Set(expected.filter(Boolean)).size).toBe(expected.filter(Boolean).length);
    });

    it('a supplement counts on top of the way out', () => {
      const back = [F('+25 €', '3 h'), F('0 €', '3 h 10 min'), F('+60 €', '2 h 50 min')];
      expect(badges([F('262 €', '3 h')], back, 1)).toEqual(['best', 'cheap', 'fast']);
      // Without a price for the way out nobody knows how much a supplement weighs; the fastest is still the fastest.
      expect(badges([F('ab 262 €', '3 h')], [F('+0 €', '3 h'), F('+100 €', '2 h 30 min'), F('+20 €', '2 h 35 min')], 1)).toEqual(['best', 'fast', '']);
    });

    it('stands on the row, and a long list keeps every badge in sight', () => {
      const many = [...Array.from({ length: 8 }, (_, i) => F(`${200 + i} €`, '3 h')), F('150 €', '9 h', '2 Stopps')];
      const feed = mount(flights(many));
      expect([...feed.querySelectorAll('.blk-flight__badge')].map(el => el.textContent)).toEqual(['Empfohlen', 'Günstigster']);
      expect([...feed.querySelectorAll('[data-pick]')].map(b => b.dataset.pick)).toEqual(['0', '1', '2', '3', '4', '8']);
    });
  });

  it('a total "ab …" names the cheapest flight, so the fares read like it', () => {
    // A real answer (2026-12-20): two travellers, the total names the cheapest of five offers.
    const feed = mount({ ...flights([row('A', '524 € (hin + zurück)'), row('B', '418 € (hin + zurück)')], null, 'ab 418 € (hin + zurück)'), pax: '2 Erwachsene' });
    expect(feed.querySelector('.blk-flight__summary b').textContent).toBe('524 €');
    feed.querySelector('[data-pick="1"]').click();
    expect(feed.querySelector('.blk-flight__summary b').textContent).toBe('418 €');
    const included = mount({ ...flights([row('A', '418 €')], [row('B', '+20 €'), row('C', '+0 €')], 'ab 418 €'), pax: '2 Erwachsene' }, 2);
    expect(included.querySelector('.blk-flight__summary b').textContent).toBe('438 €');
  });

  it('another flight opens while the old one closes, and nothing of the old drawing stays', async () => {
    const full = (no, price) => ({ ...row(no, price), from: 'München (MUC)', to: 'Lissabon (LIS)' });
    const feed = mount(flights([full('A1', '131 €'), full('A2', '140 €'), full('A3', '150 €')], [full('B1', '131 €')]));
    feed.querySelector('[data-pick="2"]').click();
    const leaving = feed.querySelector('.was-picked .blk-flight__more.is-leaving');
    expect(leaving.getAttribute('aria-hidden')).toBe('true');
    expect(leaving.closest('.blk-flight').querySelector('[data-pick]').dataset.pick).toBe('0');
    expect(feed.querySelectorAll('.is-picked')).toHaveLength(1);
    // A second tap in the middle of it takes over.
    feed.querySelector('[data-pick="1"]').click();
    expect(feed.querySelectorAll('.is-picked')).toHaveLength(1);
    await vi.waitFor(() => expect(feed.querySelector('.is-leaving')).toBe(null));
    feed.querySelector('[data-step="1"]').click();
    expect(feed.querySelectorAll('[data-pick]')).toHaveLength(1); // the old page slides out, but has no buttons any more
    expect(feed.querySelector('.blk-flight__list.is-leaving button')).toBe(null);
    await vi.waitFor(() => expect(feed.querySelector('.is-leaving')).toBe(null));
    expect(feed.querySelectorAll('.blk-flight')).toHaveLength(1);
  });

  it('uses a selected one-way fare without the old total', () => {
    const feed = mount(flights([row('A1', '262 €'), row('A2', '1.024,50 €')]));
    feed.querySelector('[data-pick="1"]').click();
    feed.querySelector('[data-book]').click();
    const text = request();
    expect(text).toContain('Gesamt: 1.024,50 €');
    expect(text).not.toContain('262 €');
  });

  it.each([['+15 €', '277 €'], ['+0 €', '262 €'], ['USD 15', 'Gesamtpreis unbekannt'], ['auf Anfrage', 'Gesamtpreis unbekannt']])('shows the same result for %s on both steps and in the request', (price, expected) => {
    const feed = mount(flights([row('A', '262 €')], [row('B', price)]));
    expect(feed.querySelector('.blk-flight__summary b').textContent).toContain(expected);
    feed.querySelector('[data-step="1"]').click();
    expect(feed.querySelector('.blk-flight__summary b').textContent).toContain(expected);
    feed.querySelector('[data-book]').click();
    expect(document.querySelector('.modal.open:not([inert]) .blk-ask .blk-total').textContent).toContain(expected);
    expect(request()).toContain(expected);
  });

  it.each(['249 € (hin + zurück)', '249 € hin und zurück', '249 €, Hin- & Rückflug', '249 € round trip'])('takes "%s" as one price for both ways', price => {
    const words = price.slice(5);
    const feed = mount(flights([row('A', price), row('B', `264 € ${words}`)], [row('C', price), row('D', `264 € ${words}`)]));
    expect([...feed.querySelectorAll('.blk-flight__price')].map(el => el.textContent)).toEqual(['249 €', '264 €']);
    expect(feed.querySelector('.blk-head__sub').textContent).toContain('Preise hin und zurück');
    expect(feed.querySelector('.blk-flight__summary b').textContent).toBe('249 €');
    // A return carries the price of the whole trip with the Orbi's own way out: it says what it costs on top.
    feed.querySelector('[data-step="1"]').click();
    expect([...feed.querySelectorAll('.blk-flight:not(.is-leaving *) .blk-flight__price')].map(el => el.textContent)).toEqual(['+0 €', '+15 €']);
    feed.querySelector('[data-pick="1"]').click();
    expect(feed.querySelector('.blk-flight__summary b').textContent).toBe('264 €');
    feed.querySelector('[data-book]').click();
    const text = request();
    expect(text).toMatch(/Gesamt: 264 €$/);
    expect(text).not.toContain('513');
  });

  it('a return priced below the way out belongs to another offer: no total', () => {
    const feed = mount(flights([row('A', '264 € (hin + zurück)')], [row('B', '249 € (hin + zurück)')]));
    expect(feed.querySelector('.blk-flight__summary b').textContent).toBe('Gesamtpreis unbekannt');
    feed.querySelector('[data-step="1"]').click();
    expect(feed.querySelector('.blk-flight__page:not(.is-leaving *) .blk-flight__price').textContent).toBe('249 €');
  });

  it('out and back are two pages like the questions of a question card', async () => {
    const feed = mount(flights([row('A', '262 €')], [row('B', '+20 €')]));
    const now = () => ({ title: feed.querySelector('.blk-flight__page:not(.is-leaving *) .blk-head__title').textContent, count: feed.querySelector('.blk-pages__count').textContent, dot: feed.querySelector('.blk-pages__dot[aria-current]').getAttribute('aria-label'), buttons: [...feed.querySelectorAll('.blk-pager__acts .btn')].map(b => b.textContent) });
    expect(now()).toEqual({ title: 'HinflugA → B', count: '1/2', dot: 'Hinflug', buttons: ['Weiter'] });
    feed.querySelector('.blk-pager__acts .btn').click();
    expect(now()).toEqual({ title: 'RückflugB → A', count: '2/2', dot: 'Rückflug', buttons: ['Zurück', 'Buchen'] });
    await vi.waitFor(() => expect(feed.querySelector('.is-leaving')).toBe(null));
    feed.querySelector('.blk-pager__acts .btn').click();
    expect(now().title).toBe('HinflugA → B');
    feed.querySelector('.blk-pages__dot[aria-label="Rückflug"]').click();
    expect(now().count).toBe('2/2');
    // With the keyboard the focus stays at the steps, so a second Enter picks no flight.
    const backwards = feed.querySelector('.blk-pager__acts .btn');
    backwards.focus(); backwards.click();
    expect(document.activeElement).toBe(feed.querySelector('.blk-pages__dot[aria-current]'));
    // One way: no pages, "Buchen" at once.
    const single = mount(flights([row('A', '262 €')]), 2);
    expect(single.querySelector('.blk-pager')).toBe(null);
    expect(single.querySelector('.blk-flight__summary [data-book]').textContent).toBe('Buchen');
  });

  const sum = feed => feed.querySelector('.blk-flight__summary b').textContent;
  const BOTH = '249 € (hin + zurück)', MORE = '264 € (hin + zurück)';
  it.each([
    // [who travels, the card's total, outbound, return, what the card may say]
    ['2 Erwachsene', '498 €', BOTH, BOTH, '498 €'], // the fares are per head
    ['2 Erwachsene', '249 €', BOTH, BOTH, '249 €'], // the fares are for all
    ['2 Erwachsene', '', BOTH, BOTH, 'Gesamtpreis unbekannt'],
    ['2 Erwachsene', '400 €', BOTH, BOTH, 'Gesamtpreis unbekannt'],
    ['2 Erwachsene', '520 €', '130 €', '130 €', '520 €'],
    ['2 Erwachsene', '260 €', '130 €', '130 €', '260 €'], // stated by the card itself
    ['1 Erwachsener', '', BOTH, BOTH, '249 €'],
    ['1 Erwachsener, 1 Kind', '', BOTH, BOTH, 'Gesamtpreis unbekannt'],
    ['', '', BOTH, BOTH, 'Gesamtpreis unbekannt'],
  ])('%s, total "%s", fares "%s" and "%s": %s', (pax, total, out, back, expected) => {
    const feed = mount({ ...flights([row('A', out)], [row('B', back)], total), pax });
    expect(sum(feed)).toBe(expected);
  });

  it('two travellers: another pick keeps the reading the card has proven', () => {
    const feed = mount({ ...flights([row('A', BOTH), row('B', MORE)], [row('C', BOTH), row('D', MORE)], '498 €'), pax: '2 Erwachsene' });
    feed.querySelector('[data-pick="1"]').click();
    expect(sum(feed)).toBe('ca. 528 €'); // the returns were priced with the first flight, not with this one
    feed.querySelector('[data-step="1"]').click();
    feed.querySelector('[data-pick="1"]').click();
    expect(sum(feed)).toBe('ca. 558 €');
    feed.querySelector('[data-book]').click();
    expect(request()).toContain('Gesamt: ca. 558 €');
  });

  it('a total that fits two readings says nothing about another pick', () => {
    // 260 € are one way per head for two, or both ways for all: the next pair could cost 280 € or stand nowhere.
    const feed = mount({ ...flights([row('A', '130 €'), row('B', '140 €')], [row('C', '130 €'), row('D', '140 €')], '260 €'), pax: '2 Erwachsene' });
    feed.querySelector('[data-pick="1"]').click();
    expect(sum(feed)).not.toBe('260 €');
  });

  it('a pick written in another way than the first one is not read like it', () => {
    const feed = mount(flights([row('A', BOTH), row('B', '130 €')], [row('C', BOTH), row('D', '130 €')], '249 €'));
    feed.querySelector('[data-pick="1"]').click();
    feed.querySelector('[data-step="1"]').click();
    feed.querySelector('[data-pick="1"]').click();
    expect(sum(feed)).toBe('Gesamtpreis unbekannt');
  });

  it.each([['1 Stopp, ca. 2 h', null], ['1 Stopp (2 h)', null], ['Direkt (A320)', null], ['1 Stopp Madrid', 'Madrid'], ['2 Stopps via London', 'London']])('"%s" names the stop %s', (stops, via) => {
    const feed = mount(flights([{ ...row('A', '131 €'), stops }]));
    const text = feed.querySelector('[data-pick]').textContent;
    if (via) expect(text).toContain(`über ${via}`); else expect(text).not.toMatch(/über|Umstieg/);
  });

  it('reads the thousands of "7.040 €" and "$7,040"', () => {
    for (const [price, total] of [['7.040 €', '7.040 €'], ['$7,040', '7.040 $'], ['1.249.000 €', '1.249.000 €'], ['7.04 €', '7,04 €'], ['12.50 €', '12,50 €']]) {
      const feed = mount(flights([row('A', price)]));
      expect(feed.querySelector('.blk-flight__summary b').textContent, price).toBe(total);
    }
  });

  it('a supplement comes on top of a price for both ways', () => {
    const feed = mount(flights([row('A', '249 € (hin + zurück)')], [row('B', '+20 €')]));
    expect(feed.querySelector('.blk-flight__summary b').textContent).toBe('269 €');
  });

  it('only the picked flight says what else is known, and nothing when nothing is', () => {
    const full = { ...row('A2', '131 €'), from: 'München (MUC)', to: 'Lissabon (LIS)', stops: '1 Stopp (Madrid)', plane: 'Airbus A320', bags: 'Handgepäck 8 kg' };
    const feed = mount(flights([row('A1', '131 €'), full]));
    expect(feed.querySelector('.blk-flight__more')).toBe(null);
    feed.querySelector('[data-pick="1"]').click();
    expect(feed.querySelector('.is-picked .blk-flight__more').textContent).toContain('Airbus A320');
    expect(feed.querySelector('.is-picked .blk-flight__row').textContent).toMatch(/MUC.*1 Stopp.*LIS.*über Madrid/s);
    expect(feed.querySelectorAll('.is-picked .blk-way__line i')).toHaveLength(1);
  });

  it('a long list shows five flights and the picked one, the rest after a tap', () => {
    const many = Array.from({ length: 9 }, (_, i) => row(`A${i}`, `${100 + i} €`));
    const feed = mount(flights(many));
    expect(feed.querySelectorAll('[data-pick]')).toHaveLength(5);
    feed.querySelector('[data-rows]').click();
    expect(feed.querySelectorAll('[data-pick]')).toHaveLength(9);
  });
});

describe('map block', () => {
  it('draws the server\'s picture, numbered pins like the list, and the attribution', () => {
    const feed = mount(block('map', { title: 'Alfama', items: ALFAMA }));
    expect(feed.querySelector('.mv-ground img').getAttribute('src')).toMatch(/^\/api\/map\?lat=38\.7\d+&lon=-9\.1\d+&z=[\d.]+&w=\d+&h=\d+&theme=(dark|light)&lang=de&covered=/);
    expect([...feed.querySelectorAll('.mv-pin')].map(p => p.textContent)).toEqual(['1', '2']);
    expect([...feed.querySelectorAll('.blk-pins .blk-pin__n')].map(p => p.textContent)).toEqual(['1', '2']);
    for (const pin of feed.querySelectorAll('.mv-pin')) expect(pin.style.translate).toMatch(/^[\d.]+px [\d.]+px$/);
    const credit = feed.querySelector('.mv-credit');
    expect(credit.textContent).toContain('© OpenStreetMap');
    expect(credit.getAttribute('href')).toBe('https://www.openstreetmap.org/copyright');
    expect(credit.getAttribute('rel')).toContain('noopener');
    expect(feed.textContent).toContain('Essen');
  });

  it('opens the large map with the same places, zoom buttons and the names beside it', () => {
    const feed = mount(block('map', { title: 'Alfama', items: ALFAMA }));
    feed.querySelector('.mv-open').click();
    const dialog = document.querySelector('.modal.open .mw');
    expect(dialog.querySelectorAll('.mv--live .mv-pin')).toHaveLength(2);
    expect(dialog.querySelectorAll('.mv-tools button')).toHaveLength(3);
    expect(dialog.querySelector('.mv-open')).toBe(null);
    expect(dialog.querySelectorAll('.mw-side .blk-pins li')).toHaveLength(2);
  });

  it('shows each number once, also when the Orbi wrote it into the names', () => {
    // Real test, 2026-12-29: "1  1. Prager Burg mit Veitsdom".
    const names = items => { document.body.innerHTML = ''; return [...mount(block('map', { title: 'Prag', items: items.map((name, i) => ({ name, lat: 50.08 + i / 100, lon: 14.4 })) })).querySelectorAll('.blk-pin b')].map(b => b.textContent); };
    expect(names(['1. Prager Burg', '2) Karlsbrücke'])).toEqual(['Prager Burg', 'Karlsbrücke']);
    expect(names(['1. FC Köln', 'Dom'])).toEqual(['1. FC Köln', 'Dom']); // a name, not a list
    expect(names(['1. FC Köln'])).toEqual(['1. FC Köln']);
    expect(names(['2. Hof', '1. Hof'])).toEqual(['2. Hof', '1. Hof']); // another order would then be lost
  });

  it('never prints style= or on…= and escapes names', () => {
    const html = blockHtml(message(block('map', { items: [{ name: '<img src=x onerror=alert(1)>"', lat: 1, lon: 1 }] })));
    expect(html).not.toMatch(/\sstyle\s*=/i);
    expect(html).not.toMatch(/<img src=x/);
    expect(html).not.toMatch(/\son\w+\s*=\s*"/i);
    expect(html).toContain('&lt;img');
  });
});

describe('hotels and places on the map', () => {
  const hotels = block('hotels', { title: 'Lissabon', nights: '7 Nächte', total: 2, items: [
    { name: 'Casa Alfama', image: '', price: '54 €', lat: 38.7118, lon: -9.1303 }, { name: 'Hotel Baixa', image: '', price: '80 €', lat: 38.7106, lon: -9.1388 },
  ] });

  const plain = block('hotels', { ...hotels, items: hotels.items.map(({ lat, lon, ...rest }) => rest) });

  it('shows the map at once, a photo card with the price at every hotel', () => {
    const feed = mount(hotels);
    expect(feed.querySelectorAll('.mv-ground img')).toHaveLength(1);
    expect([...feed.querySelectorAll('.mv-card')].map(p => /\d+ €\/Nacht/.exec(p.textContent)[0])).toEqual(['54 €/Nacht', '80 €/Nacht']);
    expect(feed.querySelector('[aria-label="Auf der Karte"]')).toBe(null);
  });

  it('is a plain list without coordinates', () => {
    const feed = mount(plain);
    expect(feed.querySelector('.mv')).toBe(null);
    expect([...feed.querySelectorAll('.blk-place b')].map(b => b.textContent.trim())).toEqual(expect.arrayContaining(['Casa Alfama', 'Hotel Baixa']));
  });

  it('says in the list when the price is for a bed in a shared room, and only then', () => {
    const line = room => { document.body.innerHTML = ''; return mount(block('hotels', { ...plain, items: [{ ...plain.items[0], area: 'Lindenthal', room }] })).querySelector('.blk-place .blk-sub').textContent; };
    expect(line('2 Betten im gemischten Schlafsaal')).toContain('Lindenthal · 2 Betten im gemischten Schlafsaal');
    expect(line('Doppelzimmer mit Balkon')).not.toContain('Doppelzimmer');
  });

  it('a price "pro Nacht" and a total "gesamt" are the same as the bare sums', () => {
    const one = extra => mount(block('hotels', { ...plain, items: [{ ...plain.items[0], ...extra }] })).querySelector('.blk-place__cost');
    for (const [price, total] of [['105 €', '738 €'], ['105 € pro Nacht', '738 € gesamt'], ['105 €/Nacht', '738 € für 7 Nächte'], ['105 € je Nacht', '738 € insgesamt']]) {
      const cost = one({ price, total });
      expect(cost.textContent.trim(), price).toBe('105 €/Nacht738 € gesamt');
      expect(cost.querySelectorAll('.is-price')).toHaveLength(2); // a sum never breaks
    }
    expect(one({ price: 'ab 105 € pro Nacht' }).textContent).toBe('ab 105 €/Nacht');
    expect(one({ price: '105 € für die Nacht' }).textContent).toBe('105 €/Nacht');
    expect(one({ price: '€105 for a night' }).textContent).toBe('€105/Nacht');
    expect(one({ price: 'auf Anfrage', total: 'ca. 700 €' }).textContent).toBe('auf Anfrage');
  });

  it('the page of a hotel says all that is known, and "Buchen" sends one clear request', () => {
    const full = { ...plain.items[0], total: '378 €', stars: 4, rating: 4.6, reviews: 1240, room: 'Doppelzimmer', breakfast: 'inklusive', cancel: 'nicht möglich', checkin: 'ab 15:00', checkout: 'bis 11:00',
      address: 'Rua 1, Lissabon', distance: '300 m bis zum Castelo', about: 'Kleines Haus.', features: ['wifi', 'swimming_pool', 'Blick auf den Tejo'], site: 'https://casa.example/', url: 'https://www.booking.com/hotel/x.html' };
    const feed = mount(block('hotels', { ...plain, title: 'Lissabon · 15.–22. Jan.', guests: '2 Erwachsene', items: [full] }));
    feed.querySelector('[data-open="0"]').click();
    const page = document.querySelector('.modal.open .mw-page');
    expect(page.querySelector('.blk-class').getAttribute('aria-label')).toBe('4 Sterne');
    for (const text of ['1.240 Bewertungen', 'Doppelzimmer', 'Frühstück inklusive', 'Stornierung nicht möglich', 'Check-in ab 15:00', '300 m bis zum Castelo', 'casa.example', 'Booking.com', '7 Nächte · 2 Erwachsene']) expect(page.textContent).toContain(text);
    expect([...page.querySelectorAll('.blk-chip')].map(c => c.textContent)).toEqual(['WLAN', 'Blick auf den Tejo']); // a bare key is no word
    expect(page.querySelectorAll('.blk-stay__terms .is-good')).toHaveLength(1); // only the breakfast is good news
    page.querySelector('[data-act="book"]').click();
    const ask = document.querySelector('.modal.open:not([inert]) .blk-ask'), sent = vi.fn(event => event.preventDefault());
    ask.querySelector('.blk-ask__wish input').value = 'hoch oben';
    window.addEventListener('orbit:card-send', sent, { once: true });
    ask.querySelector('[data-act="send"]').click();
    expect(sent.mock.calls[0][0].detail.text).toBe('Bitte buch das Hotel Casa Alfama in Lissabon:\n15.–22. Jan. · 7 Nächte · 2 Erwachsene · Doppelzimmer\nGesamt: 378 €\nWunsch: hoch oben');
  });
});

describe('narrow columns', () => {
  const withCss = async run => {
    const [{ default: tokens }, { default: css }] = await Promise.all([import('../../../crates/server/assets/core/tokens.css?raw'), import('../../../crates/server/assets/core/blocks.css?raw')]);
    const sheet = document.createElement('style');
    sheet.textContent = `${tokens}\n${css}`;
    document.head.append(sheet);
    // The app's own font: the system's is narrower and hides a line that breaks.
    const font = new FontFace('Inter', `url(${new URL('../../../crates/server/assets/fonts/InterVariable.woff2', import.meta.url).href})`, { weight: '100 900' });
    document.fonts.add(await font.load());
    try { await run(); } finally { sheet.remove(); document.fonts.delete(font); }
  };
  const boxOf = el => { const range = document.createRange(); range.selectNodeContents(el); return range.getBoundingClientRect(); };
  const sized = (card, width) => { document.body.innerHTML = ''; const feed = mount(card); feed.style.width = `${width}px`; return feed; };

  it('frost and heat keep the degree sign beside the number', () => withCss(() => {
    const days = [[-18, -10], [-9, 45], [88, 113]].map(([lo, hi], i) => ({ day: `Tag ${i}`, icon: 'sun', pct: 0, lo, hi }));
    for (const width of [300, 375, 560]) {
      const feed = sized(block('weather', { city: 'Oslo', icon: 'sun', temp: -10, cond: 'Klar', hi: -9, lo: -18, hours: [['Jetzt', 'sun', -10]], days }), width);
      expect(feed.querySelectorAll('.blk-wx__days li')).toHaveLength(3);
      for (const row of feed.querySelectorAll('.blk-wx__days li')) for (const value of [row.querySelector('.blk-sub'), row.lastElementChild]) {
        expect(boxOf(value).height, `${value.textContent} at ${width}`).toBeLessThan(25);
        expect(boxOf(value).right).toBeLessThanOrEqual(feed.getBoundingClientRect().right);
      }
    }
  }));

  it('the times of a flight stay on one line and clear of the price', () => withCss(() => {
    const row = (dep, arr, price) => ({ no: 'A1', airline: 'Lufthansa', code: 'LH', dep, arr, depAp: 'MUC', arrAp: 'JFK', price, dur: '8 h' });
    for (const width of [320, 351, 375, 400, 430, 459, 470]) for (const [dep, arr, price] of [['10:55', '22:10', '1.234,56 €'], ['10:25 PM', '11:10 AM', '$12,345.67']]) {
      const feed = sized(block('flights', { pax: '1', cls: 'Economy', total: price, legs: [{ route: 'A → B', date: '15. Jan.', rows: [row(dep, arr, price)] }] }), width);
      const [from, to] = [...feed.querySelectorAll('.blk-flight__end > b')].map(boxOf), cost = boxOf(feed.querySelector('.blk-flight__row .blk-flight__price')), way = feed.querySelector('.blk-flight__row .blk-way').getBoundingClientRect(), all = feed.getBoundingClientRect();
      const name = `${dep} ${width}`;
      expect(Math.max(from.height, to.height), name).toBeLessThan(28);
      expect(from.right, name).toBeLessThanOrEqual(way.left + 1);
      expect(to.left, name).toBeGreaterThanOrEqual(way.right - 1);
      expect(cost.right, name).toBeLessThanOrEqual(all.right);
      expect(cost.left >= to.right || cost.top >= to.bottom, name).toBe(true);
    }
  }));
});

describe('weather source', () => {
  const day = { day: 'Heute', icon: 'sun', pct: 0, lo: 1, hi: 4 };
  const weather = extra => block('weather', { city: 'München', icon: 'sun', temp: 3, cond: 'Sonnig', hi: 4, lo: 1, at: '10:00', hours: [['Jetzt', 'sun', 3]], days: [day], ...extra });

  it('names the data source in the footer, escaped', () => {
    expect(mount(weather({ source: 'Open-Meteo.com' })).querySelector('.blk-foot').textContent).toContain('Open-Meteo.com');
    document.body.innerHTML = '';
    const feed = mount(weather({ source: '<b>x</b>' }));
    expect(feed.querySelector('.blk-foot b')).toBe(null);
    document.body.innerHTML = '';
    expect(mount(weather({})).querySelector('.blk-foot').textContent).toContain('Wetterdienst');
  });

  it('highlights and leads with the day the user asked for', () => {
    const days = [day, { day: 'Mi.', icon: 'rain', pct: 60, lo: 2, hi: 9 }];
    const feed = mount(weather({ days, focus: 1 }));
    expect(feed.querySelector('.blk-wx__days .is-today').textContent).toContain('Mi.');
    expect(feed.querySelector('.blk-wx__main').textContent).toContain('Mi.');
    document.body.innerHTML = '';
    expect(mount(weather({ days })).querySelector('.blk-wx__days .is-today').textContent).toContain('Heute');
  });
});

describe('weather card', () => {
  const day = (name, lo, hi, pct = 0) => ({ day: name, icon: pct ? 'rain' : 'cloud', pct, lo, hi });
  const DAYS = [day('Heute', 0, 10), day('Do', 2, 9), day('Fr', 2, 8, 46), day('Sa', 1, 7, 40), day('So', 2, 6, 56), day('Mo', 3, 7), day('Di', 1, 5)];
  const weather = extra => block('weather', { city: 'Munich', icon: 'part', temp: 6, cond: 'Teilweise bewölkt', feels: 6, hi: 10, lo: 0, wind: '4 km/h', humid: '79 %', at: '17:47', source: 'Apple Weather', hours: [['Jetzt', 'cloud', 6], ['18 Uhr', 'part', 5]], days: DAYS, ...extra });
  afterEach(() => { localStorage.removeItem('orbit.weatherUnit'); });

  it('switches between °C and °F without changing the card data', () => {
    const card = weather();
    const feed = mount(card);
    const big = () => feed.querySelector('.blk-wx__big b').textContent;
    expect(big()).toBe('6°');
    expect(feed.querySelector('[data-unit="C"]').getAttribute('aria-pressed')).toBe('true');
    expect(feed.querySelector('.blk-wx__desc').textContent).toContain('H:10° T:0°');
    feed.querySelector('[data-unit="F"]').click();
    expect(big()).toBe('43°');
    expect(feed.querySelector('[data-unit="F"]').getAttribute('aria-pressed')).toBe('true');
    expect(feed.querySelector('.blk-wx__desc').textContent).toContain('H:50° T:32°');
    expect([...feed.querySelectorAll('.blk-wx__hours b')].map(b => b.textContent)).toEqual(['43°', '41°']);
    expect(card.temp).toBe(6);
    // The choice is the start of the next weather card.
    document.body.innerHTML = '';
    expect(mount(weather(), 2).querySelector('.blk-wx__big b').textContent).toBe('43°');
  });

  it('one switch changes every weather card of the chat at once', () => {
    const cards = { 1: weather(), 2: weather({ city: 'Berlin' }), 3: { kind: 'stack', cards: [weather({ city: 'Hamburg' }), weather({ city: 'Köln' })] } };
    const feed = document.createElement('div');
    document.body.append(feed);
    feed.innerHTML = [1, 2, 3].map(id => blockHtml(message(cards[id], id))).join('');
    hydrate(feed);
    wire(feed, id => cards[id]);
    const figures = () => [...feed.querySelectorAll('.blk-wx__big b')].map(b => b.textContent);
    const pressed = () => [...feed.querySelectorAll('[data-unit][aria-pressed="true"]')].map(b => b.dataset.unit);
    expect(figures()).toEqual(['6°', '6°', '6°', '6°']);
    feed.querySelectorAll('[data-unit="F"]')[1].click();
    expect(figures()).toEqual(['43°', '43°', '43°', '43°']);
    expect(pressed()).toEqual(['F', 'F', 'F', 'F']);
    // An opened day list of another card stays open: only the unit changes there.
    feed.querySelectorAll('[data-wxmore]')[2].click();
    feed.querySelectorAll('[data-unit="C"]')[0].click();
    expect(figures()).toEqual(['6°', '6°', '6°', '6°']);
    expect(feed.querySelectorAll('.blk-wx__days')[2].querySelectorAll('li')).toHaveLength(7);
  });

  it('the switch still works for every card when this browser keeps nothing', () => {
    const real = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
    Object.defineProperty(globalThis, 'localStorage', { configurable: true, get: () => { throw new Error('denied'); } });
    try {
      const cards = { 1: weather(), 2: weather({ city: 'Berlin' }) };
      const feed = document.createElement('div');
      document.body.append(feed);
      feed.innerHTML = [1, 2].map(id => blockHtml(message(cards[id], id))).join('');
      wire(feed, id => cards[id]);
      feed.querySelector('[data-unit="F"]').click();
      expect([...feed.querySelectorAll('.blk-wx__big b')].map(b => b.textContent)).toEqual(['43°', '43°']);
      feed.querySelector('[data-unit="C"]').click();
      expect([...feed.querySelectorAll('.blk-wx__big b')].map(b => b.textContent)).toEqual(['6°', '6°']);
    } finally { Object.defineProperty(globalThis, 'localStorage', real); }
  });

  it('the °F/°C buttons are at least 24 px high (WCAG 2.2, 2.5.8)', async () => {
    const { default: css } = await import('../../../crates/server/assets/core/blocks.css?raw');
    const sheet = document.createElement('style');
    sheet.textContent = css;
    document.head.append(sheet);
    try {
      const feed = mount(weather());
      for (const b of feed.querySelectorAll('.blk-unit__b')) expect(b.getBoundingClientRect().height).toBeGreaterThanOrEqual(24);
    } finally { sheet.remove(); }
  });

  it('shows five days and the rest behind "Mehr anzeigen"', () => {
    const feed = mount(weather());
    const rows = () => feed.querySelectorAll('.blk-wx__days li');
    expect(rows()).toHaveLength(5);
    const more = feed.querySelector('[data-wxmore]');
    expect(more.textContent).toContain('Mehr anzeigen');
    expect(more.getAttribute('aria-expanded')).toBe('false');
    more.click();
    expect(rows()).toHaveLength(7);
    expect(feed.querySelector('[data-wxmore]').textContent).toContain('Weniger anzeigen');
    document.body.innerHTML = '';
    expect(mount(weather({ days: DAYS.slice(0, 5) }), 3).querySelector('[data-wxmore]')).toBeNull();
  });

  it('shows only high and low beside the temperature and names the source in the foot', () => {
    const feed = mount(weather());
    const lines = [...feed.querySelectorAll('.blk-wx__desc .blk-sub')].map(s => s.textContent);
    expect(lines).toEqual(['H:10° T:0°']);
    expect(feed.querySelector('.blk-wx__foot').textContent).toBe('Apple Weather');
    expect(feed.querySelector('.blk-wx__days li:nth-child(3) small').textContent).toBe('46 %');
  });
});

describe('places card', () => {
  const place = { name: 'Breuninger', kind: 'Shopping', address: 'Sendlinger Str. 3', rating: 4.1, image: 'attachment:abc' };
  const here = { ...place, lat: 48.1362, lon: 11.5708 };
  const other = { name: 'Café Luitpold', kind: 'Café', address: 'Brienner Straße 11', lat: 48.1428, lon: 11.5745, images: ['attachment:a', 'attachment:b', 'attachment:a', 'https://evil.example/c.jpg'],
    about: 'Café seit 1888.', phone: '+49 89 2428750', url: 'https://www.cafe-luitpold.de/', opening_hours: 'Mo-Fr 08:00-19:00; Sa,Su 09:00-19:00', countrycode: 'DE', cuisine: 'Kaffee', features: ['outdoor', 'toString'] };
  const withCss = async run => {
    const { default: css } = await import('../../../crates/server/assets/core/blocks.css?raw');
    const sheet = document.createElement('style');
    sheet.textContent = `${css} .mw { position: relative; }`; document.head.append(sheet); // the dialog's own rule (overlay.css) is not loaded here
    try { await run(); } finally { sheet.remove(); }
  };

  it('what the Orbi said about open now holds for an hour, opening hours stay', () => {
    const shown = new Date(2026, 11, 29, 21, 0).getTime();
    const items = [{ name: 'Nur gesagt', address: 'Hier 1', open: true, hours: 'bis 22 Uhr' }, { name: 'Mit Zeiten', address: 'Hier 2', countrycode: 'DE', opening_hours: 'Mo-Su 00:00-24:00', open: true }];
    const words = () => { document.body.innerHTML = ''; return [...mount(block('places', { items, seenAt: shown })).querySelectorAll('.blk-place__text')].map(e => e.querySelector('.blk-open, .blk-closed')?.textContent ?? ''); };
    vi.useFakeTimers({ now: shown + 10 * 60e3, toFake: ['Date'] });
    try {
      expect(words()).toEqual(['Geöffnet', 'Geöffnet']);
      vi.setSystemTime(shown + 864e5);
      expect(words()).toEqual(['', 'Geöffnet']);
    } finally { vi.useRealTimers(); }
  });

  it('asked about another day it says whether the place is open then, not now', () => {
    vi.useFakeTimers({ now: new Date(2026, 11, 29, 15, 0), toFake: ['Date'] }); // a Tuesday between two meals
    try {
      const items = [{ name: 'Tattva', address: 'Hier 1', countrycode: 'DE', opening_hours: 'Mo-Fr 11:00-14:30, 17:00-22:30; Sa, Su 12:00-22:00' }, { name: 'Zu', address: 'Hier 2', countrycode: 'DE', opening_hours: 'Mo-Fr 08:00-20:00; Sa,Su off' }, { name: 'Unklar', address: 'Hier 3', open: true }];
      const words = extra => { document.body.innerHTML = ''; return [...mount(block('places', { items, ...extra })).querySelectorAll('.blk-place__text')].map(e => e.querySelector('.blk-open, .blk-closed')?.textContent ?? ''); };
      expect(words({})).toEqual(['Geschlossen', 'Geöffnet', 'Geöffnet']);
      expect(words({ day: '2027-01-02' })).toEqual(['Sa. geöffnet', 'Sa. geschlossen', '']);
      expect(words({ day: '2027-01-09' })[0]).toBe('Sa., 9.1. geöffnet');
      expect(words({ day: '2026-12-29' })).toEqual(words({})); // the day has come: now counts again
      const feed = mount(block('places', { items, day: '2027-01-02' }));
      feed.querySelector('[data-open="0"]').click();
      expect(document.querySelector('.modal.open .blk-dialog__line .blk-sub').textContent).toBe('12:00–22:00');
    } finally { vi.useRealTimers(); }
  });

  it('without a point it is a list: one line under the name, the source, no map', () => {
    const feed = mount(block('places', { source: 'Google Maps', items: [place] }));
    expect([...feed.querySelectorAll('.blk-place__text .blk-sub')].map(s => s.textContent)).toEqual(['Shopping']);
    expect(feed.querySelector('.blk-place__rate').textContent).toBe('4,1');
    expect(feed.querySelector('.blk-source').textContent).toBe('Google Maps');
    expect(feed.querySelector('.mv')).toBe(null);
    document.body.innerHTML = '';
    expect(mount(block('places', { source: 'OpenStreetMap', items: [here] }), 2).querySelector('.blk-source')).toBe(null); // the map names it
  });

  it('always shows the map, with a photo card at every place and no button to hide it', () => withCss(async () => {
    const feed = mount(block('places', { items: [here, other] }));
    const cards = [...feed.querySelectorAll('.mv-card')];
    expect(cards.map(c => c.querySelector('b').textContent)).toEqual(['Breuninger', 'Café Luitpold']);
    expect(cards.map(c => c.querySelector('img').getAttribute('src'))).toEqual(['/api/attachments/abc', '/api/attachments/a']);
    expect(cards.every(c => !c.hidden && c.style.translate)).toBe(true);
    expect(feed.querySelector('[data-map]')).toBe(null);
    expect(getComputedStyle(feed.querySelector('.blk-list')).display).toBe('none'); // every place stands on the map
    document.body.innerHTML = '';
    const mixed = mount(block('places', { items: [here, { name: 'Ohne Punkt', address: 'Hier 1' }] }), 2);
    expect(mixed.querySelectorAll('.mv-card')).toHaveLength(1);
  }));

  it('keeps the list when a place is not on the map', () => withCss(async () => {
    const feed = mount(block('places', { items: [here, { name: 'Ohne Punkt', address: 'Hier 1' }] }));
    expect(getComputedStyle(feed.querySelector('.blk-list')).display).not.toBe('none');
    expect(feed.querySelectorAll('.blk-list .blk-place')).toHaveLength(2);
  }));

  const open = () => document.querySelectorAll('.modal.open');
  const pageOf = () => document.querySelector('.modal.open .mw-page:not(.is-old)');

  it('the small card opens its page with every picture and all that is known, in one window with the map', () => {
    const feed = mount(block('places', { items: [here, other] }));
    feed.querySelectorAll('.mv-card')[1].click();
    const page = pageOf();
    expect(open()).toHaveLength(1);
    expect(document.querySelector('.modal.open .mv--live .mv-pin.is-chosen').dataset.pin).toBe('2');
    expect([...page.querySelectorAll('.blk-gal__img')].map(i => i.getAttribute('src'))).toEqual(['/api/attachments/a', '/api/attachments/b']);
    expect(page.querySelector('.blk-gal__count').textContent).toBe('1 / 2');
    page.querySelector('[data-step-pic="1"]').click();
    expect(page.querySelector('.blk-gal__count').textContent).toBe('2 / 2');
    expect(page.querySelector('[data-step-pic="1"]').disabled).toBe(true);
    expect(page.querySelector('.blk-gal__thumb[aria-current="true"]').dataset.pic).toBe('1');
    for (const text of ['Café seit 1888.', '+49 89 2428750', 'Brienner Straße 11', 'Kaffee', 'Draußen sitzen', 'Montag', '8:00–19:00']) expect(page.textContent).toContain(text);
    expect(page.querySelectorAll('.blk-chip')).toHaveLength(1); // an unknown feature is dropped
    expect(page.querySelector('.blk-fact__link[target]').getAttribute('href')).toBe('https://www.cafe-luitpold.de/');
    expect(page.querySelector('.blk-fact__link[target]').textContent.trim()).toBe('cafe-luitpold.de');
    expect(page.querySelector('a[href^="tel:"]').getAttribute('href')).toBe('tel:+49892428750');
    expect(page.querySelector('[data-maps="open"]').textContent).toBe('In Karten öffnen');
  });

  it('nothing opens on top: another place changes the page, and one goes back to the whole map', () => {
    const feed = mount(block('places', { items: [here, other] }));
    feed.querySelector('.mv-open').click();
    const card = n => document.querySelector(`.modal.open [data-card-of="${n}"], .modal.open [data-pin="${n}"]`);
    const name = () => pageOf()?.querySelector('.mw-name').textContent;
    const pressEscape = () => document.querySelector('.modal.open .mw').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    expect(name()).toBe(undefined);
    card(1).click();
    expect(name()).toBe('Breuninger');
    card(2).click();
    expect(name()).toBe('Café Luitpold');
    expect(open()).toHaveLength(1);
    pageOf().querySelector('[data-back]').click();
    expect(name()).toBe(undefined);
    expect(document.querySelector('.modal.open .is-chosen')).toBe(null);
    card(1).click();
    pressEscape(); // from the page to the map, from there out
    expect(name()).toBe(undefined);
    expect(open()).toHaveLength(1);
    pressEscape();
    expect(open()).toHaveLength(0);
  });

  it('a chosen pin stays on its point, and from one place to the next the map and the other cards stand still', () => withCss(async () => {
    const third = { name: 'Café Frischhut', address: 'Prälat-Zistl-Straße 8', lat: 48.1345, lon: 11.5749 };
    const feed = mount(block('places', { items: [here, other, third] }));
    feed.querySelectorAll('.mv-card')[0].click();
    const map = document.querySelector('.modal.open .mv--live'), part = (kind, n) => map.querySelector(`[data-${kind}="${n}"]`);
    const rest = () => vi.waitFor(() => { expect(document.querySelector('.modal.open .mw.is-open')).not.toBe(null); expect(document.getAnimations().filter(a => a.playState === 'running')).toHaveLength(0); }, { timeout: 4000 });
    const seats = () => [1, 2, 3].flatMap(n => [part('pin', n).style.translate, part('card-of', n).style.translate]);
    const onPoint = n => {
      const pin = part('pin', n).getBoundingClientRect(), box = map.getBoundingClientRect(), [x, y] = part('pin', n).style.translate.match(/-?[\d.]+/g).map(Number);
      expect(pin.left + pin.width / 2 - box.left).toBeCloseTo(x, 0);
      expect(pin.top + pin.height / 2 - box.top).toBeCloseTo(y, 0);
    };
    await rest();
    const before = seats();
    for (const n of [1, 2, 3]) onPoint(n);
    for (const n of [2, 3, 1]) {
      part('card-of', n).click();
      await rest();
      expect(part('pin', n).classList.contains('is-chosen')).toBe(true);
      expect(map.querySelectorAll('.mv-card[hidden]')).toHaveLength(1);
      for (const k of [1, 2, 3]) onPoint(k);
      expect(seats()).toEqual(before);
    }
  }));

  it('from one page to the next the photo flies over the one that is there, also after a quick second tap', () => withCss(async () => {
    const third = { name: 'Café Frischhut', address: 'Prälat-Zistl-Straße 8', lat: 48.1345, lon: 11.5749, image: 'attachment:c' };
    const feed = mount(block('places', { items: [here, other, third] }));
    feed.querySelectorAll('.mv-card')[0].click();
    const box = document.querySelector('.modal.open .mw'), src = el => el?.getAttribute('src'), tap = n => box.querySelector(`[data-card-of="${n}"]`).click();
    const still = () => vi.waitFor(() => { expect(box.matches('.is-open')).toBe(true); expect(box.querySelector('.mw-fly, .blk-gal__was, .is-arriving')).toBe(null); }, { timeout: 4000 });
    await still();
    tap(2);
    expect([...box.querySelectorAll('.mw-fly img')].map(src)).toEqual(['/api/attachments/a']);
    expect(src(pageOf().querySelector('.blk-gal__was'))).toBe('/api/attachments/abc'); // until the new one lands
    tap(3); // in the middle of the flight: the first photo lands, then this one
    expect([...box.querySelectorAll('.mw-fly img')].map(src)).toEqual(['/api/attachments/a', '/api/attachments/c']);
    expect(src(pageOf().querySelector('.blk-gal__was'))).toBe('/api/attachments/abc');
    await still();
    expect(pageOf().querySelector('.mw-name').textContent).toBe('Café Frischhut');
    expect(box.querySelectorAll('.mw-page')).toHaveLength(1);
  }));

  it('no photo of another place lands: on a page without pictures, on the way back or after three quick taps', () => withCss(async () => {
    const bare = { name: 'Ohne Bild', address: 'Hier 1', lat: 48.1345, lon: 11.5749 }, more = { name: 'Café Drei', address: 'Hier 2', lat: 48.141, lon: 11.58, image: 'attachment:d' };
    const feed = mount(block('places', { items: [here, other, bare, more] }));
    feed.querySelectorAll('.mv-card')[0].click();
    const box = document.querySelector('.modal.open .mw'), src = el => el?.getAttribute('src'), photos = () => [...box.querySelectorAll('.mw-fly img')].map(src);
    const tap = n => box.querySelector(`.mv--live [data-card-of="${n}"]:not([hidden]), .mv--live [data-pin="${n}"]`).click();
    const still = () => vi.waitFor(() => { expect(box.matches('.is-open')).toBe(true); expect(box.querySelector('.mw-fly, .blk-gal__was, .is-arriving, .mw-page.is-old')).toBe(null); }, { timeout: 4000 });
    await still();
    tap(2); tap(3);
    await vi.waitFor(() => expect(photos()).toEqual([]), { timeout: 100 });
    await still();
    expect(pageOf().querySelector('.mw-name').textContent).toBe('Ohne Bild');
    tap(1); await still();
    tap(2); tap(4); tap(1);
    const under = pageOf().querySelector('.blk-gal__was'), seen = [];
    new MutationObserver(all => seen.push(...all.map(one => one.oldValue))).observe(under, { attributeFilter: ['src'], attributeOldValue: true });
    await still();
    expect([...seen, src(under)].filter(one => one !== '/api/attachments/a')).toEqual(['/api/attachments/abc', '/api/attachments/d']); // none comes back, the last tap before wins
    tap(2); tap(4);
    pageOf().querySelector('[data-back]').click();
    await Promise.resolve(); await Promise.resolve(); await Promise.resolve();
    expect(photos().length).toBeLessThanOrEqual(1); // only the one that goes back to its card
  }));

  it('a page opened from the chat closes with one Escape', () => {
    const feed = mount(block('places', { items: [here, other] }));
    feed.querySelectorAll('.mv-card')[0].click();
    document.querySelector('.modal.open .mw').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    expect(open()).toHaveLength(0);
  });

  it('a page without pictures or details shows the address only', () => {
    const feed = mount(block('places', { items: [{ name: 'Bar', address: 'Hier 1' }] }));
    feed.querySelector('.blk-place').click();
    const page = document.querySelector('.modal.open .mw-page');
    expect(page.closest('.modal').querySelector('.blk-gal, .mv, .blk-chips, .blk-week')).toBe(null);
    expect([...page.querySelectorAll('.blk-fact .blk-label')].map(l => l.textContent)).toEqual(['Adresse']);
  });
});
