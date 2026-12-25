// The map of the chat cards. The server draws the picture (GET /api/map, crates/server/src/map_render.rs) in the app's
// light or dark look; this file puts the places on it. Two forms:
//   mapBox(spec)   HTML for a still map in a card. drawMaps(root), called by hydrate(), fills it at its real width.
//   liveMap(el)    the large map: drag, wheel, pinch, buttons, arrow keys. It stands in the window of core/map-window.js.
// Each place gets a small card with its photo beside its pin (`spec.photos`). The cards never cover each other or a pin:
// layoutMap() picks the closest zoom at which all of them fit. A place without room keeps a round pin with its photo.
// CSP: no style="" in HTML; positions are set through the DOM.
import { curve, esc, ms, reducedMotion } from './ui.js';
import { lang, t } from './i18n.js';
import { svg } from './icons.js';
import { imageSrc, stars } from './blocks.js';

const WORLD = 256, MIN_ZOOM = 2, MAX_ZOOM = 18.5;
const CARD = { w: 140, h: 132 }, TEXT_CARD = { w: 186, h: 48 }, PIN = 11, GAP = 15;
/** Half the room of a pin with its photo when its place is chosen. The cards of the others keep clear of it from the start. */
const CHOSEN = 27;
/** Free space at the edges of a still map; below it leaves room for the credit line. */
const EDGE = { x: 12, top: 12, bottom: 22 };
const MAX_CARDS = 6;
/** The strip at the right of the large map that belongs to its buttons: no card and no pin is put there. */
export const STRIP = 60;

const finite = value => value !== null && value !== '' && Number.isFinite(Number(value));
/** Web-mercator pixel of a point at a zoom (the whole world is 256 * 2^zoom pixels wide). */
export function worldPx(lat, lon, zoom) {
  const n = WORLD * 2 ** zoom, s = Math.sin(Math.max(-85.0511, Math.min(85.0511, Number(lat))) * Math.PI / 180);
  return { x: ((Number(lon) + 180) / 360) * n, y: (0.5 - Math.log((1 + s) / (1 - s)) / (4 * Math.PI)) * n };
}
/** The point at a web-mercator pixel (the inverse of worldPx). */
export function worldPoint(x, y, zoom) {
  const n = WORLD * 2 ** zoom;
  return { lat: (Math.atan(Math.sinh(Math.PI * (1 - (2 * y) / n))) * 180) / Math.PI, lon: (((x / n) * 360) % 360 + 360) % 360 - 180 };
}

/** How far `x` lies from `mid` on a world `world` pixels wide, the shorter way round (across the date line too). */
const across = (x, mid, world) => x - mid - Math.round((x - mid) / world) * world;

/**
 * The view on the way from `a` to `b` (`p` from 0 to 1). The zoom changes evenly around the one point that stays where it
 * is, so a move that zooms as well is one straight motion and never swings.
 */
export function between(a, b, p) {
  const from = worldPx(a.lat, a.lon, 0), to = worldPx(b.lat, b.lon, 0), z = a.z + (b.z - a.z) * p;
  if (Math.abs(to.x - from.x) > WORLD / 2) to.x += to.x < from.x ? WORLD : -WORLD; // the shorter way round
  const near = 2 ** a.z, far = 2 ** b.z;
  const axis = k => {
    if (Math.abs(b.z - a.z) < .02) return from[k] + (to[k] - from[k]) * p;
    const fixed = (to[k] * far - from[k] * near) / (far - near);
    return fixed + ((from[k] - fixed) * near) / 2 ** z;
  };
  return { ...worldPoint(axis('x'), axis('y'), 0), z };
}

// ---------------------------------------------------------------- where the cards stand
/** Places of a card around its pin, best first: above, below, beside, then shifted. */
const spots = ({ w, h }, gap = GAP) => [[-w / 2, -h - gap], [-w / 2, gap], [gap, -h / 2], [-w - gap, -h / 2], [-w * .22, -h - gap], [-w * .78, -h - gap], [-w * .22, gap], [-w * .78, gap], [gap, -h * .85], [-w - gap, -h * .85], [gap, -h * .15], [-w - gap, -h * .15]];
const apart = (a, b, gap) => a.x + a.w + gap <= b.x || b.x + b.w + gap <= a.x || a.y + a.h + gap <= b.y || b.y + b.h + gap <= a.y;
/**
 * Chooses a spot for the card of every point. `limit` ({ w, h }) bounds the box around all pins and cards; without it
 * only overlaps count. `view` ({ x, y, w, h }) is the free part of the large map: a card stands where most of it is seen.
 * `keep` is the half size of the room around a pin that the cards of other places leave free.
 * Returns the cards (null where there was no room), their number and the box.
 */
export function placeCards(points, sizes, limit = null, before = [], view = null, keep = PIN) {
  const shared = (a, b) => Math.max(0, Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x)) * Math.max(0, Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y));
  const hidden = card => (view ? card.w * card.h - shared(card, view) : 0);
  const around = size => points.map(p => ({ x: p.x - size, y: p.y - size, w: size * 2, h: size * 2 })), pins = around(keep);
  const grow = (box, r) => ({ x0: Math.min(box.x0, r.x), y0: Math.min(box.y0, r.y), x1: Math.max(box.x1, r.x + r.w), y1: Math.max(box.y1, r.y + r.h) });
  const start = around(PIN).reduce(grow, { x0: Infinity, y0: Infinity, x1: -Infinity, y1: -Infinity });
  const order = points.map((_, i) => i).filter(i => sizes[i]).slice(0, MAX_CARDS);
  let best = { count: -1, cards: [], box: start }, steps = 6000;
  const cards = points.map(() => null);
  const go = (at, count, box) => {
    if (count > best.count) best = { count, cards: cards.map(c => c && { ...c }), box };
    if (at === order.length) return count === order.length;
    if (--steps < 0 || count + order.length - at <= best.count) return false;
    const i = order[at], size = sizes[i];
    const list = spots(size).map(([dx, dy], side) => { const card = { x: points[i].x + dx, y: points[i].y + dy, w: size.w, h: size.h, side }; return { card, cut: hidden(card) }; });
    // While the large map moves, a card keeps its side as long as it is seen there.
    list.sort((a, b) => a.cut - b.cut || (b.card.side === before[i]) - (a.card.side === before[i]));
    for (const { card } of list) {
      const next = grow(box, card);
      if (limit && (next.x1 - next.x0 > limit.w || next.y1 - next.y0 > limit.h)) continue;
      if (!cards.every(c => !c || apart(c, card, 6)) || !pins.every((p, k) => k === i || apart(p, card, 3))) continue;
      cards[i] = card;
      if (go(at + 1, count + 1, next)) return true;
      cards[i] = null;
    }
    return go(at + 1, count, box);
  };
  go(0, 0, start);
  return best;
}
/** The cards with room around every pin; only where places stand too close for that, right beside the pins. */
function seatCards(points, sizes, before, view) {
  const roomy = placeCards(points, sizes, null, before, view, CHOSEN);
  if (roomy.count === sizes.slice(0, MAX_CARDS).filter(Boolean).length) return roomy.cards;
  const close = placeCards(points, sizes, null, before, view);
  return (close.count > roomy.count ? close : roomy).cards;
}

/**
 * The view that shows every pin, with its card, as large as possible: centre, zoom and the pixel of each pin and card
 * in a `w` x `h` picture. `center` and `zoom` are kept when they are given. `corner` is the size of the button at the top
 * right, which no card may cover, `pin` half the size of a pin that has no card.
 */
export function layoutMap(pins, { w, h, sizes = [], center = null, zoom = null, corner = 0, pin = PIN }) {
  const limit = { w: w - EDGE.x * 2, h: h - EDGE.top - EDGE.bottom };
  // Across the date line the shorter way round counts.
  const wide = pins.length > 1 && Math.max(...pins.map(p => p.lon)) - Math.min(...pins.map(p => p.lon)) > 180;
  const at = z => pins.map(p => worldPx(p.lat, wide && p.lon < 0 ? p.lon + 360 : p.lon, z));
  const finish = (z, mid, cards) => {
    const left = mid.x - w / 2, top = mid.y - h / 2;
    return {
      ...worldPoint(mid.x, mid.y, z), z,
      pins: at(z).map((p, i) => ({ ...pins[i], x: p.x - left, y: p.y - top, card: cards[i] ? { ...cards[i], x: cards[i].x - left, y: cards[i].y - top } : null })),
    };
  };
  if (center || !pins.length) {
    const z = finite(zoom) ? Number(zoom) : 15, mid = worldPx(center?.lat ?? 0, center?.lon ?? 0, z);
    return finish(z, mid, seatCards(at(z), sizes));
  }
  const one = at(0), span = k => Math.max(...one.map(p => p[k])) - Math.min(...one.map(p => p[k]));
  const edge = pins.some((_, i) => !sizes[i]) ? pin : PIN; // a pin with its photo is larger than the dot of a card
  const fits = Math.min(Math.log2(Math.max(1, limit.w - edge * 2) / Math.max(span('x'), 1e-9)), Math.log2(Math.max(1, limit.h - edge * 2) / Math.max(span('y'), 1e-9)));
  // Places in the same street: closer, until the nearest two stand well apart.
  const nearest = Math.min(...one.flatMap((p, i) => one.slice(i + 1).map(q => Math.hypot(p.x - q.x, p.y - q.y))));
  const closest = pins.length > 1 ? Math.max(16.5, Math.min(17.5, Math.log2(100 / Math.max(nearest, 1e-9)))) : 15.6;
  const top = finite(zoom) ? Number(zoom) : Math.max(MIN_ZOOM, Math.min(closest, Math.floor(fits * 4) / 4));
  const wanted = sizes.slice(0, MAX_CARDS).filter(Boolean).length;
  /** The best view from `top` down to `deep` levels further out, with `keep` around every pin. */
  const search = (keep, deep) => {
    let best = null;
    for (let z = top; z >= Math.max(MIN_ZOOM, top - deep); z -= .25) {
      const points = at(z), { count, cards, box } = placeCards(points, sizes, limit, [], null, keep);
      const mid = { x: (box.x0 + box.x1) / 2, y: (box.y0 + box.y1) / 2 + (EDGE.bottom - EDGE.top) / 2 };
      // Room that is left moves everything aside from the button.
      const free = { x: Math.max(0, (limit.w - box.x1 + box.x0) / 2), y: Math.max(0, (limit.h - box.y1 + box.y0) / 2) };
      const taken = [...cards.filter(Boolean), ...points.map(p => ({ x: p.x - PIN, y: p.y - PIN, w: PIN * 2, h: PIN * 2 }))];
      const clear = [[0, 0], [1, 0], [0, -1], [1, -1]].map(([dx, dy]) => ({ x: mid.x + dx * free.x, y: mid.y + dy * free.y }))
        .find(m => taken.every(r => apart(r, { x: m.x + w / 2 - corner, y: m.y - h / 2, w: corner, h: corner }, 2)));
      const score = count * 2 + (clear ? 1 : 0);
      if (!best || score > best.score) best = { score, count, z, cards, mid: clear || mid };
      if (finite(zoom) || (count >= wanted && clear)) break;
    }
    return best;
  };
  // Further out the places only come closer together: then rather the cards right beside their pins than a tiny town.
  let best = search(CHOSEN, 1.5);
  if (best.count < wanted) { const close = search(PIN, 3); if (close.count > best.count) best = close; }
  return finish(best.z, best.mid, best.cards);
}

// ---------------------------------------------------------------- drawing
const dark = () => document.documentElement.dataset.theme !== 'light';
/** `covered` are boxes (x, y, w, h) of the picture with pins and cards on them: the server writes no names there. */
export const mapUrl = ({ lat, lon, z }, w, h, covered = []) => `/api/map?lat=${lat.toFixed(5)}&lon=${lon.toFixed(5)}&z=${z.toFixed(2)}&w=${Math.round(w)}&h=${Math.round(h)}&theme=${dark() ? 'dark' : 'light'}&lang=${lang}${covered.length ? `&covered=${covered.slice(0, 80).map(b => b.map(Math.round).join(',')).join(';')}` : ''}`;
/** The boxes of the pins and cards of a layout; `pin` is how wide a pin without a card is. */
const boxesOf = (pins, pin, dx = 0, dy = 0) => pins.flatMap(p => { const r = p.card ? 8 : pin / 2; return [[p.x - r + dx, p.y - r + dy, r * 2, r * 2], ...(p.card ? [[p.card.x + dx, p.card.y + dy, p.card.w, p.card.h]] : [])]; });
const pinSize = spec => (spec.photos ? 42 : 28), pinRoom = spec => (spec.photos ? CHOSEN : 14);
/** Pictures drawn already, so a redraw of the chat shows the map at once instead of an empty box for a moment. */
const drawn = new Map(), loaded = new WeakSet(); // `complete` of an image is not reliable for this in WebKit
function picture(url, className) {
  const kept = drawn.get(url);
  if (kept && !kept.isConnected) { kept.className = className; kept.classList.toggle('is-loading', !loaded.has(kept)); return kept; }
  const image = new Image();
  image.className = className; image.alt = ''; image.draggable = false; image.decoding = kept ? 'sync' : 'async';
  if (!kept) image.classList.add('is-loading');
  image.addEventListener('load', () => { loaded.add(image); image.classList.remove('is-loading'); }, { once: true });
  image.addEventListener('error', () => { if (drawn.get(url) === image) drawn.delete(url); image.remove(); }, { once: true }); // the pins stay on the plain ground
  image.src = url;
  drawn.set(url, image);
  if (drawn.size > 24) drawn.delete(drawn.keys().next().value);
  return image;
}

const sizeOf = (pin, i, photos) => (!photos || i >= MAX_CARDS ? null : pin.image ? CARD : TEXT_CARD);
const sizesOf = spec => spec.pins.map((pin, i) => sizeOf(pin, i, spec.photos));
/** One place on the map: its pin, and its photo card when there is room. Both open the place. */
function pinHtml(p, i, { photos }) {
  if (!photos) return `<span class="mv-pin" data-pin="${p.n}" role="img" aria-label="${esc(p.name || t('Ort', 'Place'))}" title="${esc(p.name || '')}">${p.n}</span>`;
  const src = imageSrc(p.image), label = esc([p.name, p.price && `${p.price}${p.per || ''}`, [p.state, p.rest].filter(Boolean).join(' ')].filter(Boolean).join(', '));
  const pin = `<button type="button" class="mv-pin${src ? ' mv-pin--photo' : ' mv-pin--icon'}" data-pin="${p.n}" data-open="${p.n - 1}" aria-label="${label}" title="${esc(p.name)}">${src ? `<img src="${esc(src)}" alt="" data-else="${p.icon || 'mappin'}" draggable="false">` : svg(p.icon || 'mappin', 16)}</button>`;
  if (!sizeOf(p, i, photos)) return pin;
  const line = p.price ? `<b class="mv-card__price">${esc(p.price)}</b>${esc(p.per || '')}` : p.state ? `<span class="${p.open ? 'blk-open' : 'blk-closed'}">${esc(p.state)}</span>` : esc(p.rest || '');
  return `${pin}<button type="button" class="mv-card${src ? '' : ' mv-card--text'}" data-card-of="${p.n}" data-open="${p.n - 1}" aria-label="${label}">
      ${src ? `<span class="mv-card__pic"><img src="${esc(src)}" alt="" data-else="${p.icon || 'mappin'}" draggable="false"></span>` : `<span class="mv-card__icon">${svg(p.icon || 'mappin', 16)}</span>`}
      <span class="mv-card__text"><b>${esc(p.name)}</b>${line || p.rating != null ? `<span>${p.rating != null ? `${stars(p.rating)}${line ? ' · ' : ''}` : ''}${line}</span>` : ''}</span></button>`;
}
const CREDIT = `<a class="mv-credit" href="https://www.openstreetmap.org/copyright" target="_blank" rel="noopener noreferrer">© OpenMapTiles © OpenStreetMap</a>`;

/** Items with a point as pins; `n` is the place in the list, so list and map share the numbers. */
export const pinsOf = (items, more = () => ({})) => items.map((item, i) => ({ n: i + 1, name: item.name, lat: item.lat, lon: item.lon, ...more(item) }))
  .filter(p => finite(p.lat) && finite(p.lon)).map(p => ({ ...p, lat: Number(p.lat), lon: Number(p.lon) }));

/**
 * A still map for a card; the whole map is a button (data-bigmap) for the large one. `spec`: { pins, photos, center, zoom,
 * label, size }. `size` names the height: '' or 'tall' (many places); `whole` says that no entry of the list is missing here.
 */
export function mapBox({ pins, photos = false, whole = true, center = null, zoom = null, label = t('Karte', 'Map'), size = '' }) {
  if (!pins.length && !center) return '';
  return `<div class="mv${size ? ` mv--${size}` : ''}" role="group" aria-label="${esc(label)}"${photos ? ' data-photos' : ''} data-map-view="${esc(JSON.stringify({ pins, photos, whole, center, zoom }))}">
    <div class="mv-ground"></div><button type="button" class="mv-open" data-bigmap="1" aria-label="${esc(t(`${label} groß ansehen`, `Enlarge ${label}`))}"><span class="mv-round" aria-hidden="true">${svg('expand', 14)}</span></button>
    <div class="mv-pins">${pins.map((p, i) => pinHtml(p, i, { photos })).join('')}</div>${CREDIT}</div>`;
}

/** `translate`, not `transform`: CSS applies `scale` before a transform, so a pin that grows would also move away from its point. */
const put = (el, x, y) => { el.style.translate = `${x.toFixed(1)}px ${y.toFixed(1)}px`; };
/** Moves pins and cards to where the layout wants them; a card without room is hidden, its pin shows the photo instead.
 *  The place `chosen` is open beside the map: its card went into its pin, which stands out; the card's seat stays free. */
function arrange(root, pins, chosen = null) {
  for (const p of pins) {
    const pin = root.querySelector(`[data-pin="${p.n}"]`), card = root.querySelector(`[data-card-of="${p.n}"]`);
    put(pin, p.x, p.y);
    pin.classList.toggle('is-chosen', p.n === chosen);
    if (!card) continue;
    const shown = !!p.card && p.n !== chosen;
    card.hidden = !shown;
    pin.classList.toggle('mv-pin--dot', shown);
    pin.tabIndex = shown ? -1 : 0;
    pin.setAttribute('aria-hidden', String(shown)); // the card beside it is the same button
    if (p.card) {
      put(card, p.card.x, p.card.y);
      // The small point of the card leads to its pin.
      const inX = Math.max(16, Math.min(p.card.w - 16, p.x - p.card.x)), inY = Math.max(16, Math.min(p.card.h - 16, p.y - p.card.y));
      card.dataset.side = p.y >= p.card.y + p.card.h ? 'up' : p.y <= p.card.y ? 'down' : p.x <= p.card.x ? 'right' : 'left';
      card.style.setProperty('--tip-x', `${inX.toFixed(1)}px`); card.style.setProperty('--tip-y', `${inY.toFixed(1)}px`);
    }
  }
}
/** A card relative to its pin, so it can travel with it. */
const beside = p => p.card && { ...p.card, dx: p.card.x - p.x, dy: p.card.y - p.y };

const layouts = new Map();
function layoutOf(el) {
  const w = Math.round(el.clientWidth) || 560, h = Math.round(el.clientHeight) || 360;
  const spec = JSON.parse(el.dataset.mapView), key = `${w}x${h}${el.dataset.mapView}`;
  if (!layouts.has(key)) {
    if (layouts.size > 60) layouts.clear();
    const view = layoutMap(spec.pins, { w, h, sizes: sizesOf(spec), center: spec.center, zoom: spec.zoom, corner: 50, pin: pinRoom(spec) });
    layouts.set(key, spec.photos ? { ...view, pins: sideBySide(view.pins, view.pins.map(p => !p.card)) } : view);
  }
  return { w, h, spec, view: layouts.get(key) };
}
/** What a still map shows: its size, its view, its cards and its picture. The large map starts and ends as exactly this. */
export function stillOf(el) {
  const { w, h, view } = layoutOf(el);
  return { w, h, lat: view.lat, lon: view.lon, z: view.z, sides: view.pins.map(beside), src: el.querySelector('.mv-img')?.getAttribute('src') || '' };
}
function drawStill(el) {
  const { w, h, spec, view } = layoutOf(el);
  el.querySelector('.mv-ground').replaceChildren(picture(mapUrl(view, w, h, boxesOf(view.pins, pinSize(spec))), 'mv-img'));
  arrange(el, view.pins);
  el.dataset.width = String(w);
  // Every place stands on the map with its card: the list below would only say it again.
  el.toggleAttribute('data-complete', spec.photos && spec.whole && view.pins.every(p => p.card));
}

const still = new Set();
const watch = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(entries => {
  for (const { target } of entries) {
    if (!target.isConnected) { watch.unobserve(target); still.delete(target); } else if (target.clientWidth && Math.abs(target.clientWidth - Number(target.dataset.width)) > 1) drawStill(target);
  }
});
/** Draws every still map below `root`. */
export function drawMaps(root) {
  for (const el of root.querySelectorAll('.mv[data-map-view]')) { drawStill(el); still.add(el); watch?.observe(el); }
}
if (typeof window !== 'undefined') window.addEventListener('orbit:theme', () => {
  for (const el of [...still]) if (el.isConnected) (el.redrawMap || drawStill)(el); else still.delete(el);
});

// ---------------------------------------------------------------- the large map
/** HTML of the large map; liveMap() brings it to life once it is in the page. */
export const liveBox = ({ pins, photos = false, center = null, zoom = null, label = t('Karte', 'Map') }) => `<div class="mv mv--live" tabindex="0" role="group" aria-label="${esc(label)}" data-live-map="${esc(JSON.stringify({ pins, photos, center, zoom }))}">
    <div class="mv-ground"></div><div class="mv-pins">${pins.map((p, i) => pinHtml(p, i, { photos })).join('')}</div>
    <div class="mv-tools"><span class="mv-zoom"><button type="button" data-zoom="1" aria-label="${t('Näher', 'Zoom in')}">${svg('plus', 16)}</button><button type="button" data-zoom="-1" aria-label="${t('Weiter weg', 'Zoom out')}">${svg('minus', 16)}</button></span><button type="button" class="mv-round" data-fit="1" aria-label="${t('Alle Orte zeigen', 'Show all places')}">${svg('target', 16)}</button></div>${CREDIT}</div>`;

const FREE = { left: 0, top: 0, right: STRIP, bottom: 0 };
/** The photo of a card inside it, and the photo pin of a place without a card: where a picture flies from and to. */
const PHOTO = { x: 4, y: 4, w: 132, h: 82, r: 12 }, ROUND = { x: -21, y: -21, w: 42, h: 42, r: 21 };
/** The picture is larger than the map, so a short drag shows no empty ground. */
const margin = size => Math.min(2400, Math.round(size * 1.4));
/**
 * The map's picture is a large drawing (over a megabyte of lines). Moved as it is, WebKit draws all of it again for every
 * frame, so the large map shows it as a canvas: drawn once, then only shifted and scaled. The last ones are kept.
 */
const painted = new Map();
const keptShot = url => { const canvas = painted.get(url); return canvas && !canvas.isConnected ? canvas : null; };
function paint({ url, w, h }, image) {
  const canvas = document.createElement('canvas'), scale = Math.min(Math.max(1, devicePixelRatio || 1), 2, Math.sqrt(9e6 / (w * h)));
  canvas.className = 'mv-shot'; canvas.width = Math.round(w * scale); canvas.height = Math.round(h * scale);
  canvas.style.width = `${w}px`; canvas.style.height = `${h}px`;
  canvas.getContext('2d').drawImage(image, 0, 0, canvas.width, canvas.height);
  painted.set(url, canvas);
  if (painted.size > 3) painted.delete(painted.keys().next().value);
  return canvas;
}
/** Fetches a picture; `then(draw)` runs when it is here, and draw() gives the canvas. */
function fetchShot(shot, then, failed) {
  const image = new Image();
  image.addEventListener('load', () => then(() => keptShot(shot.url) || paint(shot, image)), { once: true });
  if (failed) image.addEventListener('error', failed, { once: true });
  image.src = shot.url;
}
/** The view on all places, with the free part of the map `room` (what nothing covers) in its middle. */
function wholeOf(spec, w, h, room = FREE) {
  const free = { w: Math.max(120, w - room.left - room.right), h: Math.max(120, h - room.top - room.bottom) };
  const all = layoutMap(spec.pins, { ...free, sizes: free.w >= 320 && free.h >= 340 ? sizesOf(spec) : [], center: spec.center, zoom: spec.zoom, pin: pinRoom(spec) });
  const c = worldPx(all.lat, all.lon, all.z);
  return { ...worldPoint(c.x + (room.right - room.left) / 2, c.y + (room.bottom - room.top) / 2, all.z), z: all.z, sides: all.pins.map(beside) };
}
/** The pixel of every pin in the view `v` of a `w` x `h` map. */
export const project = (pins, v, w, h) => { const mid = worldPx(v.lat, v.lon, v.z); return pins.map(p => { const q = worldPx(p.lat, p.lon, v.z); return { ...p, x: across(q.x, mid.x, WORLD * 2 ** v.z) + w / 2, y: q.y - mid.y + h / 2 }; }); };
/** Round photo pins (the places `alone`, without a card) that would cover each other stand side by side, so each stays in reach. */
export function sideBySide(points, alone = points.map(() => true), room = 46) {
  const out = points.map(p => ({ ...p }));
  for (let round = 0; round < 8; round++) {
    let moved = false;
    for (let i = 0; i < out.length; i++) for (let j = i + 1; j < out.length; j++) {
      if (!alone[i] || !alone[j]) continue;
      const a = out[i], b = out[j], x = b.x - a.x, y = b.y - a.y, d = Math.hypot(x, y);
      if (d > room - .1) continue;
      const push = (room - d) / 2, [dx, dy] = d < .01 ? [push, 0] : [x / d * push, y / d * push];
      a.x -= dx; a.y -= dy; b.x += dx; b.y += dy; moved = true;
    }
    if (!moved) break;
  }
  return out;
}
const withCards = (points, sides) => points.map((p, i) => ({ ...p, card: sides[i] ? { ...sides[i], x: p.x + sides[i].dx, y: p.y + sides[i].dy } : null }));
function shotOf(spec, v, sides, w, h) {
  const iw = margin(w), ih = margin(h);
  return { lat: v.lat, lon: v.lon, z: v.z, w: iw, h: ih, url: mapUrl(v, iw, ih, boxesOf(withCards(project(spec.pins, v, w, h), sides), pinSize(spec), (iw - w) / 2, (ih - h) / 2)) };
}
/** Fetches and draws the first picture of the large map (`w` x `h`) before it is opened: the pointer is on the small one. */
export function warmMap(el, w, h) {
  const spec = JSON.parse(el.dataset.mapView), all = wholeOf(spec, w, h), shot = shotOf(spec, all, all.sides, w, h);
  if (!painted.has(shot.url)) fetchShot(shot, draw => draw());
}

/**
 * Drag, wheel, pinch, buttons and keys for a liveBox(). `from` (stillOf) is the small map it grows out of: it starts with
 * the same view, cards and picture. `room()` says how much of each side something else covers ({ left, top, right, bottom }).
 * Returns { go, home, photo, stop }.
 */
export function liveMap(el, { from = null, room = () => FREE } = {}) {
  const spec = JSON.parse(el.dataset.liveMap), sizes = sizesOf(spec);
  const ground = el.querySelector('.mv-ground'), index = n => spec.pins.findIndex(p => p.n === n);
  let w = 0, h = 0, view = null, goal = null, sides = [], chosen = null, aim = null;
  let plain = null; // where the cards stood before one of them stepped aside for a chosen place
  let frame = 0, timer = 0, kept = [], shots = [], wanted = null, gone = false;
  const free = () => { const r = room(); return { x: r.left, y: r.top, w: w - r.left - r.right, h: h - r.top - r.bottom }; };
  const exact = v => project(spec.pins, v, w, h);
  /** Where the pins are drawn: at their place, only photo pins that would cover each other are moved apart. */
  const points = (v = view, stand = sides) => (spec.photos ? sideBySide(exact(v), stand.map(s => !s)) : exact(v));
  /** The pictures under the current view: each was drawn for its own centre and zoom and is moved and scaled to fit. */
  const draw = (at = points()) => {
    const mid = worldPx(view.lat, view.lon, view.z);
    for (const shot of shots) {
      const p = worldPx(shot.lat, shot.lon, view.z), scale = 2 ** (view.z - shot.z);
      shot.image.style.transform = `translate(${(across(p.x, mid.x, WORLD * 2 ** view.z) + w / 2 - shot.w * scale / 2).toFixed(1)}px, ${(p.y - mid.y + h / 2 - shot.h * scale / 2).toFixed(1)}px) scale(${scale.toFixed(4)})`;
    }
    arrange(el, withCards(at, sides), chosen);
  };
  /** Where the map rests, or will rest when the travel that runs now is over. */
  const resting = () => (frame && !goal && aim ? { ...aim.view, sides: aim.stand } : { ...(goal || view), sides });
  /** Where every card stands best in a view: beside its pin, in the free part, on the side it had last when that is as good. */
  const seats = v => {
    const at = exact(v), seen = free(), roomy = seen.w >= 320 && seen.h >= 340;
    const shown = at.map((p, i) => (roomy && sizes[i] && p.x > seen.x - 20 && p.x < seen.x + seen.w + 20 && p.y > seen.y - 20 && p.y < seen.y + seen.h + 20 ? sizes[i] : null));
    kept = spec.pins.map((_, i) => sides[i]?.side ?? kept[i]);
    return seatCards(at, shown, kept, seen).map((c, i) => c && { ...c, dx: c.x - at[i].x, dy: c.y - at[i].y });
  };
  /** The photo of the chosen place is larger than its dot was: a card it would cover steps aside, or becomes a pin again. */
  const aside = (v, stand) => {
    const i = index(chosen);
    if (i < 0) return stand;
    const at = exact(v), seen = free(), zone = { x: at[i].x - CHOSEN, y: at[i].y - CHOSEN, w: CHOSEN * 2, h: CHOSEN * 2 }, next = [...stand];
    const inside = c => c.x >= seen.x && c.y >= seen.y && c.x + c.w <= seen.x + seen.w && c.y + c.h <= seen.y + seen.h;
    const boxOf = (s, k) => ({ x: at[k].x + s.dx, y: at[k].y + s.dy, w: s.w, h: s.h });
    stand.forEach((s, k) => {
      if (!s || k === i || apart(boxOf(s, k), zone, 0)) return;
      const places = [...spots(s), ...spots(s, CHOSEN + 3)].map(([dx, dy]) => ({ ...s, dx, dy })).filter(to => {
        const card = boxOf(to, k);
        return apart(card, zone, 0) && next.every((o, j) => !o || j === k || j === i || apart(boxOf(o, j), card, 6)) && at.every((p, j) => j === k || j === i || apart({ x: p.x - PIN, y: p.y - PIN, w: PIN * 2, h: PIN * 2 }, card, 3));
      });
      next[k] = places.find(to => inside(boxOf(to, k))) || places[0] || null;
    });
    return next;
  };
  const lay = (shot, fade) => {
    const { image } = shot;
    ground.append(image); shots.push(shot); draw();
    const clear = () => { const at = shots.indexOf(shot); if (at > 0) for (const old of shots.splice(0, at)) old.image.remove(); };
    if (fade && !reducedMotion()) image.animate({ opacity: [0, 1] }, { duration: ms(220), easing: 'ease' }).finished.then(clear, () => {}); else clear();
  };
  /** Orders the picture of a view. Drawing it takes a moment, so that waits until nothing moves. */
  const shoot = (v = view, stand = sides) => {
    const shot = shotOf(spec, v, stand, w, h);
    if (wanted?.url === shot.url) return;
    wanted = shot;
    const enter = async draw => {
      for (let i = 0; i < 40 && frame; i++) await new Promise(requestAnimationFrame);
      if (!gone && wanted === shot) lay({ ...shot, image: draw() }, shots.length > 0);
    };
    const kept = keptShot(shot.url);
    if (kept) enter(() => kept); else fetchShot(shot, enter, () => { if (wanted === shot) wanted = null; });
  };
  const halt = () => { cancelAnimationFrame(frame); frame = 0; goal = null; clearTimeout(timer); };
  const clock = duration => (reducedMotion() ? null : el.animate([], { duration: ms(duration), easing: curve('orbit-ease-out') }));
  /**
   * Travels to a view, with the cards on the sides `stand`. `time` is a running animation: map, pins and cards follow its
   * progress, so they move as one with whatever it moves. Another travel or a hand on the map takes over at any moment.
   */
  const travel = (to, stand, time, rest = true) => {
    halt();
    const start = view, was = sides;
    const step = () => {
      const p = time ? time.effect.getComputedTiming().progress ?? 1 : 1;
      view = p < 1 ? between(start, to, p) : { lat: to.lat, lon: to.lon, z: to.z };
      sides = stand.map((s, i) => s && (p < 1 && was[i] ? { ...s, dx: was[i].dx + (s.dx - was[i].dx) * p, dy: was[i].dy + (s.dy - was[i].dy) * p } : s));
      frame = p < 1 ? requestAnimationFrame(step) : 0;
      // A pin that gets or loses its card glides to its new place as well.
      if (p < 1 && spec.photos) { const to = points(view, stand); draw(points(view, was).map((a, i) => ({ ...a, x: a.x + (to[i].x - a.x) * p, y: a.y + (to[i].y - a.y) * p }))); } else draw();
      if (p === 1 && rest) shoot();
    };
    aim = { view: to, stand };
    step();
  };
  /** The map came to rest: cards that stand better elsewhere move there, then a picture for this view is drawn. */
  const settle = (wait = 130) => {
    clearTimeout(timer);
    timer = setTimeout(() => {
      plain = seats(view);
      const stand = aside(view, plain), same = stand.every((s, i) => (!s && !sides[i]) || (s && sides[i] && Math.hypot(s.dx - sides[i].dx, s.dy - sides[i].dy) < .5));
      travel(view, stand, same ? null : clock(240));
    }, wait);
  };
  const show = next => { view = next; draw(); };
  const limited = v => ({ lat: Math.max(-84, Math.min(84, v.lat)), lon: v.lon, z: Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, v.z)) });
  const panned = (dx, dy, v = view) => { const c = worldPx(v.lat, v.lon, v.z); return limited({ ...worldPoint(c.x + dx, c.y + dy, v.z), z: v.z }); };
  const middle = () => { const f = free(); return { x: f.x + f.w / 2, y: f.y + f.h / 2 }; };
  /** The same point of the map stays under (x, y) while the zoom changes. */
  const zoomed = (z, { x, y } = middle(), v = view) => {
    const to = Math.max(MIN_ZOOM, Math.min(MAX_ZOOM, z)), under = panned(x - w / 2, y - h / 2, v), c = worldPx(under.lat, under.lon, to);
    return limited({ ...worldPoint(c.x - (x - w / 2), c.y - (y - h / 2), to), z: to });
  };
  /** Glides to a view; a wheel or a second click only moves the goal. The same speed on a 60 and a 120 Hz screen. */
  const glide = next => {
    if (frame && !goal) halt(); // a travel ends here, the hand goes on
    clearTimeout(timer);
    goal = next;
    if (reducedMotion()) { show(next); halt(); return settle(); }
    if (frame) return;
    let last = 0;
    const step = now => {
      const part = 1 - Math.exp(-Math.min(50, last ? now - last : 16) / 60), c = worldPx(view.lat, view.lon, view.z), g = worldPx(goal.lat, goal.lon, view.z);
      last = now;
      const near = Math.abs(goal.z - view.z) < .004 && Math.hypot(across(g.x, c.x, WORLD * 2 ** view.z), g.y - c.y) < .4;
      show(near ? goal : between(view, goal, part));
      if (near) { halt(); settle(0); } else frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
  };
  const whole = () => wholeOf(spec, w, h, room());
  /**
   * The view for a chosen place. In one town all places stay in sight beside its page, so the next one is a tap away. Only
   * when they lie far apart, or the hand had zoomed in already, the map goes close to the one. From one page to the next
   * (`stay`) the map and every card stand still as long as the place is in sight.
   */
  const closeTo = (n, stay = false) => {
    if (stay) {
      const now = resting(), p = points(now)[index(n)], f = free();
      if (p.x > f.x + 30 && p.x < f.x + f.w && p.y > f.y + 30 && p.y < f.y + f.h - 30) return { ...now, sides: plain || now.sides };
    }
    const all = whole();
    if (all.z >= 12 && (view?.z ?? 0) < all.z + 1) return { lat: all.lat, lon: all.lon, z: all.z, sides: all.sides };
    const pin = spec.pins[index(n)], z = Math.max(view?.z ?? 0, 14.5), m = middle(), c = worldPx(pin.lat, pin.lon, z);
    return limited({ ...worldPoint(c.x + w / 2 - m.x, c.y + h / 2 - m.y, z), z });
  };
  /**
   * Shows the place `n` (null: none is chosen) and returns the view it left with its cards, to come back to (`to`). Without
   * `to` it shows the place, or all places.
   */
  const go = (n, { time = null, to = null } = {}) => {
    const left = resting(), next = to || (index(n) < 0 ? whole() : closeTo(n, chosen != null));
    chosen = index(n) < 0 ? null : n;
    plain = next.sides || seats(next);
    travel(next, aside(next, plain), time);
    return left;
  };
  /** Where the photo of a place is in the map: now, or (`end`) when the travel that just began is over. */
  const photo = (n, end = false) => {
    const i = index(n), v = end ? aim.view : view, stand = end ? aim.stand : sides;
    if (i < 0 || !spec.pins[i].image) return null;
    const p = points(v, stand)[i], seated = stand[i] && n !== chosen, box = seated ? PHOTO : ROUND;
    return { x: p.x + (seated ? stand[i].dx : 0) + box.x, y: p.y + (seated ? stand[i].dy : 0) + box.y, w: box.w, h: box.h, r: box.r };
  };
  /** The picture of the small map, on top: it is what one sees first and last. */
  const layStill = from => {
    const image = new Image();
    image.decoding = 'sync'; image.alt = ''; image.draggable = false; image.className = 'mv-shot'; image.src = from.src;
    image.width = from.w; image.height = from.h;
    const shot = { ...from, image };
    ground.append(image); shots.push(shot);
    return shot;
  };
  /** Back into the small map it came from: its view, its cards, its picture. */
  const home = (small, time) => {
    chosen = null;
    if (small.src) layStill(small).image.animate({ opacity: [0, 1] }, { duration: ms(260), easing: 'ease' });
    travel(small, small.sides, time, false);
  };
  const start = () => {
    w = el.clientWidth; h = el.clientHeight;
    if (!w || !h) return;
    el.classList.add('is-instant'); // the first cards are there at once
    if (from && !view) {
      view = { lat: from.lat, lon: from.lon, z: from.z }; sides = from.sides;
      const all = whole(), first = shotOf(spec, all, all.sides, w, h), warm = keptShot(first.url);
      if (warm) { wanted = { ...first, image: warm }; lay(wanted, false); } else shoot(all, all.sides);
      if (from.src) {
        const small = layStill(from);
        if (warm) small.image.animate({ opacity: [1, 0] }, { duration: ms(260), easing: 'ease', fill: 'forwards' }).finished.then(() => { small.image.remove(); shots = shots.filter(s => s !== small); }, () => {});
      }
    } else {
      const next = chosen == null ? whole() : closeTo(chosen);
      view = { lat: next.lat, lon: next.lon, z: next.z }; plain = next.sides || seats(view); sides = aside(view, plain);
      shoot();
    }
    draw();
    el.getBoundingClientRect(); // the cards take their places before they may fade again
    el.classList.remove('is-instant');
  };
  el.redrawMap = () => { shots.forEach(s => s.image.remove()); shots = []; wanted = null; shoot(); };
  still.add(el);

  // ---- pointer: one finger or the mouse drags (and glides on a little), two fingers pinch
  const touches = new Map();
  let hold = null, trail = [], moved = false;
  const spread = () => { const [a, b] = [...touches.values()]; return { d: Math.hypot(a.x - b.x, a.y - b.y), x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 }; };
  const local = event => { const box = el.getBoundingClientRect(); return { x: event.clientX - box.left, y: event.clientY - box.top }; };
  el.addEventListener('pointerdown', event => {
    if (event.button || event.target.closest('a, .mv-tools')) return;
    halt();
    touches.set(event.pointerId, local(event));
    hold = touches.size === 2 ? { pinch: spread(), view } : { at: local(event), view };
    trail = []; moved = false;
  });
  el.addEventListener('pointermove', event => {
    if (!touches.has(event.pointerId) || !hold) return;
    const at = local(event);
    touches.set(event.pointerId, at);
    if (hold.pinch && touches.size === 2) { const now = spread(); moved = true; return show(panned(hold.pinch.x - now.x, hold.pinch.y - now.y, zoomed(hold.view.z + Math.log2(now.d / hold.pinch.d), hold.pinch, hold.view))); }
    if (!hold.at) return;
    if (!moved && Math.hypot(at.x - hold.at.x, at.y - hold.at.y) < 4) return;
    if (!moved) { moved = true; el.setPointerCapture?.(event.pointerId); el.classList.add('is-dragging'); }
    trail.push({ ...at, time: event.timeStamp }); trail = trail.filter(p => event.timeStamp - p.time < 90);
    show(panned(hold.at.x - at.x, hold.at.y - at.y, hold.view));
  });
  const up = event => {
    if (!touches.delete(event.pointerId)) return;
    if (touches.size) { hold = { at: [...touches.values()][0], view }; return; }
    hold = null; el.classList.remove('is-dragging');
    if (!moved) return settle();
    const a = trail[0], b = trail.at(-1), time = a && b ? b.time - a.time : 0;
    // A hand that rests before it lets go throws nothing.
    const speed = time > 20 && event.timeStamp - b.time < 60 ? { x: (b.x - a.x) / time, y: (b.y - a.y) / time } : { x: 0, y: 0 };
    if (Math.hypot(speed.x, speed.y) > .25 && event.type === 'pointerup') glide(panned(-speed.x * 130, -speed.y * 130)); else settle(0);
  };
  el.addEventListener('pointerup', up); el.addEventListener('pointercancel', up);
  // The click after a drag must not open the card it ended on.
  el.addEventListener('click', event => { if (moved) { event.stopPropagation(); event.preventDefault(); moved = false; } }, true);
  el.addEventListener('wheel', event => {
    event.preventDefault();
    const step = -event.deltaY * (event.deltaMode ? 16 : 1) * (event.ctrlKey ? .012 : .0032);
    glide(zoomed((goal || view).z + Math.max(-1, Math.min(1, step)), local(event)));
  }, { passive: false });
  // Two fingers on a Mac trackpad: WebKit reports them as a gesture, not as a wheel.
  let pinch = null;
  el.addEventListener('gesturestart', event => { event.preventDefault(); halt(); pinch = { z: view.z, view, at: local(event) }; });
  el.addEventListener('gesturechange', event => { event.preventDefault(); if (pinch) show(zoomed(pinch.z + Math.log2(event.scale), pinch.at, pinch.view)); });
  el.addEventListener('gestureend', event => { event.preventDefault(); pinch = null; settle(0); });
  el.addEventListener('dblclick', event => { if (!event.target.closest('button, a')) glide(zoomed((goal || view).z + 1, local(event))); });
  el.addEventListener('click', event => {
    const tool = event.target.closest('[data-zoom], [data-fit]');
    if (tool?.dataset.fit) { const all = whole(), to = { lat: all.lat, lon: all.lon, z: all.z }; plain = all.sides; travel(to, aside(to, plain), clock(420)); } else if (tool) glide(zoomed((goal || view).z + Number(tool.dataset.zoom)));
  });
  el.addEventListener('keydown', event => {
    if (event.target !== el) return;
    const move = { ArrowLeft: [-90, 0], ArrowRight: [90, 0], ArrowUp: [0, -90], ArrowDown: [0, 90] }[event.key], zoom = { '+': 1, '=': 1, '-': -1 }[event.key];
    if (!move && !zoom) return;
    event.preventDefault();
    glide(move ? panned(...move, goal || view) : zoomed((goal || view).z + zoom));
  });
  const size = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(() => { if (!gone && (el.clientWidth !== w || el.clientHeight !== h)) { halt(); start(); } });
  start(); size?.observe(el);
  return { go, home, photo, stop: () => { gone = true; halt(); size?.disconnect(); still.delete(el); } };
}
