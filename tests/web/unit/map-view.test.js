import { afterEach, describe, expect, it } from 'vitest';
import { between, drawMaps, layoutMap, liveBox, liveMap, mapBox, mapUrl, pinsOf, placeCards, project, sideBySide, worldPoint, worldPx } from '../../../crates/server/assets/core/map-view.js';

// The map of the cards: geometry, the small photo cards beside the pins, the still and the large map.
const CARD = { w: 140, h: 132 };
const MUNICH = [{ n: 1, name: 'A', lat: 48.1311, lon: 11.5709 }, { n: 2, name: 'B', lat: 48.1428, lon: 11.5745 }, { n: 3, name: 'C', lat: 48.1346, lon: 11.5752 }, { n: 4, name: 'D', lat: 48.1393, lon: 11.5866 }];
const apart = (a, b) => a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;

afterEach(() => { document.body.innerHTML = ''; });

describe('geometry', () => {
  it('puts the world at 256 * 2^zoom pixels, and back', () => {
    expect(worldPx(0, 0, 3).x).toBeCloseTo(1024);
    expect(worldPx(0, -180, 2).x).toBeCloseTo(0);
    expect(worldPx(85, 180, 0).x).toBeCloseTo(256);
    for (const [lat, lon] of [[48.1372, 11.5756], [38.7118, -9.1303], [-33.86, 151.2], [64.1, -179.9]]) {
      const p = worldPx(lat, lon, 15.25), back = worldPoint(p.x, p.y, 15.25);
      expect(back.lat).toBeCloseTo(lat, 5);
      expect(back.lon).toBeCloseTo(lon, 5);
    }
  });

  it('travels from view to view around the one point that stays where it is', () => {
    const a = { lat: 48.137, lon: 11.575, z: 14 }, b = { lat: 48.14, lon: 11.59, z: 15.5 };
    for (const [p, v] of [[0, a], [1, b]]) { const at = between(a, b, p); expect(at.z).toBeCloseTo(v.z); expect(at.lat).toBeCloseTo(v.lat, 6); expect(at.lon).toBeCloseTo(v.lon, 6); }
    // That point: where its pixel is the same in both views.
    const px = (v, q) => { const c = worldPx(v.lat, v.lon, v.z), r = worldPx(q.lat, q.lon, v.z); return [r.x - c.x, r.y - c.y]; };
    const ca = worldPx(a.lat, a.lon, 0), cb = worldPx(b.lat, b.lon, 0), n = 2 ** a.z, f = 2 ** b.z, fixed = worldPoint((cb.x * f - ca.x * n) / (f - n), (cb.y * f - ca.y * n) / (f - n), 0);
    for (const p of [.25, .5, .75]) px(between(a, b, p), fixed).forEach((value, i) => expect(value).toBeCloseTo(px(a, fixed)[i], 1));
    expect(between({ lat: 0, lon: 179, z: 5 }, { lat: 0, lon: -179, z: 5 }, .5).lon).toBeCloseTo(-180, 3); // the short way round
  });

  it('the large map shows places on both sides of the date line where the small one does', () => {
    for (const pins of [[[-36.85, 174.76], [21.31, -157.86]], [[35.68, 139.69], [37.77, -122.42]], [[35.68, 139.69], [40.71, -74]]].map(list => list.map(([lat, lon], i) => ({ n: i + 1, lat, lon })))) {
      const small = layoutMap(pins, { w: 852, h: 780 });
      project(pins, small, 852, 780).forEach((pin, i) => { expect(pin.x).toBeCloseTo(small.pins[i].x, 3); expect(pin.x).toBeGreaterThan(0); expect(pin.x).toBeLessThan(852); });
    }
  });

  it('numbers the places by their spot in the list and leaves out one without a point', () => {
    expect(pinsOf([{ name: 'A' }, { name: 'B', lat: '1', lon: 2 }, { name: 'C', lat: '', lon: 3 }])).toEqual([{ n: 2, name: 'B', lat: 1, lon: 2 }]);
  });
});

describe('photo cards', () => {
  const check = view => {
    const cards = view.pins.filter(p => p.card).map(p => p.card);
    cards.forEach((a, i) => cards.slice(i + 1).forEach(b => expect(apart(a, b)).toBe(true)));
    for (const pin of view.pins) for (const other of view.pins) if (other.card && other !== pin) expect(apart(other.card, { x: pin.x - 8, y: pin.y - 8, w: 16, h: 16 })).toBe(true);
  };

  it('all four stand in the picture and cover neither each other, nor a pin, nor the button', () => {
    for (const w of [560, 680]) {
      const view = layoutMap(MUNICH, { w, h: 360, sizes: MUNICH.map(() => CARD), corner: 50 });
      expect(view.pins.every(p => p.card)).toBe(true);
      check(view);
      for (const { card } of view.pins) {
        expect(card.x).toBeGreaterThanOrEqual(0); expect(card.y).toBeGreaterThanOrEqual(0);
        expect(card.x + card.w).toBeLessThanOrEqual(w); expect(card.y + card.h).toBeLessThanOrEqual(360);
        expect(apart(card, { x: w - 50, y: 0, w: 50, h: 50 })).toBe(true);
      }
    }
  });

  it('places in one house get as many cards as there is room for, quickly', () => {
    const same = Array.from({ length: 12 }, (_, i) => ({ n: i + 1, name: String(i), lat: 48.137, lon: 11.575 }));
    const start = performance.now();
    const view = layoutMap(same, { w: 560, h: 360, sizes: same.map(() => CARD) });
    expect(performance.now() - start).toBeLessThan(400);
    expect(view.pins.filter(p => p.card).length).toBeGreaterThanOrEqual(2);
    check({ pins: view.pins.filter(p => p.card) });
  });

  it('a narrow chat still shows every place', () => {
    const view = layoutMap(MUNICH, { w: 320, h: 360, sizes: MUNICH.map(() => CARD) });
    for (const pin of view.pins) { expect(pin.x).toBeGreaterThan(0); expect(pin.x).toBeLessThan(320); expect(pin.y).toBeGreaterThan(0); expect(pin.y).toBeLessThan(360); }
  });

  // Three real hotels (2026-12-20), two of them in the same street.
  const ALFAMA = [{ n: 1, lat: 38.712779, lon: -9.1307435 }, { n: 2, lat: 38.7128092, lon: -9.1298172 }, { n: 3, lat: 38.7131013, lon: -9.1260356 }];

  it('hotels in one street: the photo of a chosen one fits beside the cards of the others', () => {
    for (const [w, h] of [[542, 360], [940, 700]]) {
      const view = layoutMap(ALFAMA, { w, h, sizes: ALFAMA.map(() => CARD), corner: 50 });
      expect(view.pins.every(p => p.card)).toBe(true);
      for (const pin of view.pins) for (const other of view.pins) if (other !== pin) expect(apart(other.card, { x: pin.x - 25, y: pin.y - 25, w: 50, h: 50 }), `${w}: ${pin.n} and the card of ${other.n}`).toBe(true);
    }
  });

  it('round photo pins never cover each other, also in one house', () => {
    const at = sideBySide([{ x: 100, y: 100 }, { x: 100, y: 100 }, { x: 110, y: 104 }, { x: 400, y: 50 }]);
    at.forEach((a, i) => at.slice(i + 1).forEach(b => expect(Math.hypot(a.x - b.x, a.y - b.y)).toBeGreaterThan(40)));
    expect(at[3]).toEqual({ x: 400, y: 50 });
    // A place with a card keeps its exact point.
    expect(sideBySide([{ x: 100, y: 100 }, { x: 110, y: 100 }], [true, false])).toEqual([{ x: 100, y: 100 }, { x: 110, y: 100 }]);
  });

  it('forty places in one quarter are laid out without a pause', () => {
    const many = Array.from({ length: 40 }, (_, i) => ({ n: i + 1, lat: 38.7128 + (i % 7) * .0004, lon: -9.1307 + Math.floor(i / 7) * .0005 }));
    const start = performance.now(), view = layoutMap(many, { w: 560, h: 460, sizes: many.map((_, i) => (i < 6 ? CARD : null)), corner: 50, pin: 27 });
    expect(performance.now() - start).toBeLessThan(400);
    expect(view.pins.filter(p => p.card).length).toBeGreaterThanOrEqual(3);
  });

  it('a card keeps its side while the large map moves', () => {
    const points = [{ x: 300, y: 300 }];
    expect(placeCards(points, [CARD]).cards[0].side).toBe(0);
    expect(placeCards(points, [CARD], null, [2]).cards[0].side).toBe(2);
  });

  it('in the large map a card turns to the side where all of it is seen, and stays clear of the page and the buttons', () => {
    const view = { x: 400, y: 0, w: 440, h: 600 }; // a page covers the left, the buttons have the strip at the right
    for (const at of [{ x: 620, y: 40 }, { x: 410, y: 300 }, { x: 620, y: 590 }, { x: 830, y: 200 }, { x: 405, y: 25 }]) {
      const [card] = placeCards([at], [CARD], null, [0], view).cards;
      expect(card.x >= 400 && card.y >= 0 && card.x + card.w <= 840 && card.y + card.h <= 600, JSON.stringify({ at, card })).toBe(true);
    }
  });

  it('two places on both sides of the date line are near each other, far ones far out', () => {
    const near = layoutMap([{ n: 1, lat: 0, lon: 179.9 }, { n: 2, lat: 0, lon: -179.9 }], { w: 560, h: 360 });
    expect(near.z).toBeGreaterThan(8);
    expect(Math.abs(near.lon)).toBeCloseTo(180, 3);
    expect(layoutMap([{ n: 1, lat: 48.1, lon: 11.5 }, { n: 2, lat: 41.4, lon: 2.2 }], { w: 560, h: 360 }).z).toBeLessThan(7);
    expect(layoutMap([], { w: 560, h: 360, center: { lat: 1, lon: 2 }, zoom: 9 })).toMatchObject({ z: 9, pins: [] });
  });
});

describe('the still map', () => {
  const mount = (spec, width = 560) => {
    const host = document.createElement('div');
    host.style.width = `${width}px`;
    host.innerHTML = mapBox(spec);
    document.body.append(host);
    const map = host.querySelector('.mv');
    map.style.cssText = 'height: 360px; position: relative;';
    drawMaps(host);
    return map;
  };

  it('asks for a picture of its own size, with the places of pins and cards', () => {
    const map = mount({ pins: MUNICH, photos: true });
    const url = new URL(map.querySelector('.mv-ground img').src);
    expect(url.pathname).toBe('/api/map');
    expect([url.searchParams.get('w'), url.searchParams.get('h')]).toEqual(['560', '360']);
    expect(url.searchParams.get('covered').split(';').length).toBe(8);
    expect(map.querySelectorAll('.mv-card')).toHaveLength(4);
  });

  it('shows the same picture element after the chat was drawn again', () => {
    const first = mount({ pins: MUNICH }).querySelector('.mv-ground img').src;
    document.body.innerHTML = '';
    expect(mount({ pins: MUNICH }).querySelector('.mv-ground img').src).toBe(first);
  });

  it('is nothing without a place and a centre', () => { expect(mapBox({ pins: [] })).toBe(''); });

  it('carries the theme and the language in the address', () => {
    expect(mapUrl({ lat: 1, lon: 2, z: 15.25 }, 300, 200)).toMatch(/^\/api\/map\?lat=1\.00000&lon=2\.00000&z=15\.25&w=300&h=200&theme=(dark|light)&lang=de$/);
  });
});

describe('the large map', () => {
  const open = () => {
    document.body.innerHTML = liveBox({ pins: MUNICH, photos: true });
    const map = document.querySelector('.mv--live');
    map.style.cssText = 'width: 900px; height: 600px; position: relative;';
    const { stop } = liveMap(map);
    const at = n => map.querySelector(`[data-pin="${n}"]`).style.translate.match(/-?[\d.]+/g).map(Number);
    return { map, stop, at };
  };
  const pointer = (map, type, x, y, id = 1) => { const box = map.getBoundingClientRect(); map.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: id, clientX: box.left + x, clientY: box.top + y })); };

  it('follows the pointer, and a drag does not open the card it ends on', () => {
    const { map, stop, at } = open();
    map.setPointerCapture = () => {};
    const [x, y] = at(1);
    let opened = 0;
    map.addEventListener('click', event => { if (event.target.closest('[data-open]')) opened++; });
    pointer(map, 'pointerdown', 400, 300); pointer(map, 'pointermove', 420, 310); pointer(map, 'pointermove', 460, 340);
    expect(at(1)[0]).toBeCloseTo(x + 60, 0);
    expect(at(1)[1]).toBeCloseTo(y + 40, 0);
    pointer(map, 'pointerup', 460, 340);
    map.querySelector('.mv-card').click();
    expect(opened).toBe(0);
    map.querySelector('.mv-card').click();
    expect(opened).toBe(1);
    stop();
  });

  it('two fingers zoom around the point between them', () => {
    const { map, stop, at } = open();
    const gap = () => Math.hypot(at(1)[0] - at(2)[0], at(1)[1] - at(2)[1]), before = gap();
    pointer(map, 'pointerdown', 400, 300, 1); pointer(map, 'pointerdown', 500, 300, 2);
    pointer(map, 'pointermove', 350, 300, 1); pointer(map, 'pointermove', 550, 300, 2);
    expect(gap() / before).toBeCloseTo(2, 1);
    stop();
  });

  it('the buttons zoom in and show all places again', async () => {
    const { map, stop, at } = open();
    const gap = () => Math.hypot(at(1)[0] - at(2)[0], at(1)[1] - at(2)[1]), before = gap();
    map.querySelector('[data-zoom="1"]').click();
    await expect.poll(gap).toBeCloseTo(before * 2, 0);
    map.querySelector('[data-fit]').click();
    await expect.poll(gap).toBeCloseTo(before, 0);
    stop();
  });
});
