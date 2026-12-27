// Block cards of step 7 (ADR 29): what an Orbi shows in the chat besides text. One module draws them for the
// app (chat.js) and for the card gallery, so both look the same.
//   messages.card = { kind: 'block', v: 1, type, rev, ...data }   drawn by blockHtml()
//   messages.card = { kind: 'stack', v: 1, rev, cards: [block, …] } several cards in one message, one under the other;
//   card i > 0 carries data-card="i", its client state is kept under "<message id>:i" (card 0 keeps the message id).
// The server checks the data (crates/server/src/cards); this file still escapes everything it prints.
// CSP: no style="" and no on*="" anywhere. Colours and widths go in data-c, data-l, data-r and data-w and are set
// as custom properties by hydrate() right after the HTML is in the page.
// ask() opens a summary of a booking with a field for a wish; every other request is sent at once. Only the pay card approves
// payment (ADR 31). Both go only to the chat the card was used in (chatOf), never to one opened meanwhile.
import { composing, curve, esc, loadingRing, modal, ms, reducedMotion } from './ui.js';
import { toast } from './app.js';
import { speak, t } from './i18n.js';
import { svg } from './icons.js';
import { hostOf, logoHtml, siteLabel } from './brand-logos.js';
import { DRAW as SHOP, ACT as SHOP_ACT, drawProducts } from './blocks-shop.js';
import { DRAW as FLIGHTS, ACT as FLIGHTS_ACT } from './blocks-flights.js';
import { DRAW as TRAVEL, ACT as TRAVEL_ACT, drawMaps } from './blocks-travel.js';
import { DRAW as DAY, ACT as DAY_ACT } from './blocks-day.js';
import { DRAW as CALENDAR, ACT as CALENDAR_ACT, joinCalendars } from './blocks-calendar.js';

export { esc, svg, modal };
export const VERSION = 1;

// ---------------------------------------------------------------- small helpers the type files share
/** An https link for href="", or '' (never javascript:, data: or http:). */
export const safeUrl = value => {
  try { const url = new URL(String(value)); return url.protocol === 'https:' ? url.href : ''; } catch { return ''; }
};
/** Only `attachment:<id>` (→ /api/attachments/<id>) is a picture; anything else is dropped. */
export const imageSrc = value => {
  const text = String(value ?? '');
  const id = /^attachment:([\w-]{1,200})$/.exec(text)?.[1];
  return id ? `/api/attachments/${encodeURIComponent(id)}` : '';
};
/** A card picture, or without one a quiet tile with the icon `other`. */
export const img = (value, className, alt, other) => {
  const src = imageSrc(value);
  return src ? `<img class="${className}" src="${esc(src)}" alt="${esc(alt)}" data-else="${other}" loading="lazy" decoding="async">` : `<span class="${className} blk-noimg" aria-hidden="true">${svg(other, 20)}</span>`;
};
/** A card picture that cannot be loaded gives its place to the same quiet tile, never to the browser's broken picture. `data-else` names the icon. */
if (typeof document !== 'undefined') document.addEventListener('error', ({ target: image }) => {
  if (!(image instanceof HTMLImageElement) || !image.dataset.else) return;
  const tile = document.createElement('span');
  tile.className = `${image.className} blk-noimg`; tile.innerHTML = svg(image.dataset.else, 20);
  if (image.alt) { tile.setAttribute('role', 'img'); tile.setAttribute('aria-label', image.alt); } else tile.setAttribute('aria-hidden', 'true');
  tile.classList.remove('is-arriving');
  image.replaceWith(tile);
}, true);
const HEX = /^#[0-9a-f]{6}$/i;
/** A data-c="…" attribute for a valid #rrggbb colour, else nothing; hydrate() turns it into --c. */
export const dataC = value => HEX.test(String(value)) ? ` data-c="${esc(value)}"` : '';
/** The small shop logo before a shop name (the name is printed beside it, so it stays hidden from screen readers). */
/**
 * A shop as logoHtml() wants it. The page of an item is often a price comparison ("Otto" on idealo.de), whose own logo would
 * be the wrong one: an address counts only when it carries the shop's name. "expert.de" as a name is an address itself.
 */
export const shopOf = (name, url) => {
  const plain = text => String(text).toLowerCase().replace(/[^a-z0-9]/g, ''), label = siteLabel(hostOf(url));
  return { name: String(name).replace(/ marketplace$/i, ''), domain: hostOf(name), url: label && plain(name).includes(plain(label)) ? url : '', kinds: SHOP_KINDS };
};
export const fav = (name, color, url) => logoHtml(shopOf(name, url), { cls: 'blk-fav', letter: String(name).slice(0, 1), color });
/** Name matches for a shop: shops, booking sites, rail. */
export const SHOP_KINDS = ['shop', 'stay', 'rail'];
/**
 * A photo is painted only when all of it is here. WebKit keeps the small version it draws of a large photo: painted while
 * half of the file had arrived, it stayed half for good. A picture seen before is in memory, so a redraw does not blink.
 */
const arrived = new Set();
export function wholePictures(root) {
  for (const image of root.querySelectorAll('img[src^="/api/attachments/"]')) {
    const src = image.getAttribute('src');
    if (image.complete && image.naturalWidth) arrived.add(src);
    if (image.complete || arrived.has(src)) continue;
    image.classList.add('is-arriving');
    image.addEventListener('load', () => {
      arrived.add(src); image.classList.remove('is-arriving');
      if (getComputedStyle(image).opacity === '1') image.animate({ opacity: [0, 1] }, { duration: ms(180), easing: 'ease' });
    }, { once: true });
    image.addEventListener('error', () => image.classList.remove('is-arriving'), { once: true });
  }
}
export const stars = value => `<span class="blk-rating">${svg('starfill', 12)}${esc(String(value).replace('.', t(',', '.')))}</span>`;
/** List cards (products, hotels, places) show the first 6 of 7 or more entries until "Alle N zeigen" is tapped. A long list
 *  (up to 200 entries) then grows by STEP at a time ("Weitere M zeigen"), so no tap draws hundreds of pictures at once. */
export const FIRST = 6;
export const STEP = 48;
const shownCount = (items, view) => Math.min(items.length, view?.count || FIRST);
export const shownOf = (items, view) => items.slice(0, shownCount(items, view));
export function moreButton(items, view) {
  const shown = shownCount(items, view), rest = items.length - shown;
  if (rest <= 0) return '';
  const label = shown === FIRST && rest <= STEP ? t(`Alle ${items.length} zeigen`, `Show all ${items.length}`)
    : t(`Weitere ${Math.min(STEP, rest)} zeigen · noch ${rest}`, `Show ${Math.min(STEP, rest)} more · ${rest} left`);
  return `<button type="button" class="btn blk-wide blk-all" data-all="1">${label}</button>`;
}
export const head = (title, sub, right = '') => `<div class="blk-head"><div><b class="blk-head__title">${title}</b>${sub ? `<span class="blk-head__sub">${sub}</span>` : ''}</div>${right}</div>`;
/** The chat a card belongs to (chat.js marks its column with `data-chat-key`), read when the card is used: a dialog
 *  opened from it may outlive a switch to another chat (⌘K, a link), and its request must never go there. */
export const chatOf = host => host?.closest?.('[data-chat-key]')?.dataset.chatKey || '';
/** Only the chat can accept a request, and only the chat it came from (`chat`). Neither action uses the composer or its
 *  attachments. Resolves to 'sent' (the server has it), 'moved' (another chat is open now) or 'failed'. `clientId` is
 *  the request's key: the same key retries the same send; `replaces` names an earlier failed key with other text. */
async function dispatchRequest(text, chat, clientId, replaces = null) {
  const event = new CustomEvent('orbit:card-send', { detail: { text, chat, clientId, replaces }, cancelable: true });
  window.dispatchEvent(event);
  if (!event.defaultPrevented) return { status: event.detail.moved ? 'moved' : 'failed', clientId };
  const answer = await event.detail.sent;
  return { status: answer?.sent === false ? 'failed' : 'sent', clientId: answer?.clientId || clientId };
}
const failed = () => t('Anfrage nicht gesendet. Versuch es noch einmal.', 'Request not sent. Try again.');
const moved = () => t('Nicht gesendet: Die Anfrage gehört zu einem anderen Chat. Öffne ihn wieder, um sie zu senden.', 'Not sent: this request belongs to another chat. Open it again to send it.');
/** The button of a request while it is on its way, and for a moment after it arrived: a ring, then a tick. It is only
 *  aria-disabled (the handlers check `off`): a disabled button would drop the keyboard focus to the page. */
const off = button => button.getAttribute('aria-disabled') === 'true';
const busy = button => { const html = button.innerHTML; button.style.minWidth = `${button.offsetWidth}px`; button.style.minHeight = `${button.offsetHeight}px`; button.setAttribute('aria-disabled', 'true'); button.innerHTML = loadingRing(14); return () => { button.innerHTML = html; button.style.minWidth = ''; button.style.minHeight = ''; button.removeAttribute('aria-disabled'); }; };
const tick = button => { speak(button.closest('[data-lang]')?.dataset.lang); button.innerHTML = `<span class="blk-sent">${svg('check', 14)}${t('Gesendet', 'Sent')}</span>`; speak(null); }; // the card's own language, also after the send
/** The chat is drawn anew the moment a request becomes a message: the same button of the new card takes over the ring or
 *  the tick of the old one (hydrate), so the tick is seen and a second tap meanwhile asks for nothing twice. */
const asked = new Map(); // place of the button → { state: 'busy' | 'sent', free: Map(button → its way back) }
const placeOf = button => { const host = button.closest('.blk[data-block][data-message-id]'); return host ? `${host.dataset.messageId} ${host.dataset.card || 0} ${JSON.stringify({ ...button.dataset })}` : button; };
function showAsked(place, button) {
  const entry = asked.get(place);
  if (!entry) return;
  if (!entry.free.has(button)) entry.free.set(button, busy(button));
  if (entry.state === 'sent') tick(button);
}
const askedButtons = place => (typeof place === 'string' ? [...document.querySelectorAll('.blk[data-block][data-message-id] .btn')].filter(button => placeOf(button) === place) : [place]);
/**
 * The sheet of a booking in the chat `chat` (see chatOf): `body` (HTML) sums up what is booked, a field takes a wish, the foot
 * says what it costs (`total`) and sends `text(wish)`. `wire(card)` may wire the body.
 * The sheet closes only once the request arrived.
 */
export function ask({ title, body, wish = '', total = '', button, text, wire: own }, host, chat = chatOf(host)) {
  let attempt = null; // { text, clientId } of the last failed try
  const ctl = openDialog({
    title, className: 'blk-dialog blk-ask', start: '[data-act="send"]', outsideCloses: false,
    body: `<div class="blk-ask__body">${body}</div>${wish ? `<label class="blk-ask__wish">${svg('pencil', 14)}<input type="text" maxlength="300" placeholder="${esc(wish)}" aria-label="${esc(wish)}"></label>` : ''}<div class="dialog-error" role="alert" hidden></div>`,
    foot: `${total ? `<div class="blk-total"><div><span class="blk-label">${t('Gesamt', 'Total')}</span><b class="blk-money">${esc(total)}</b></div></div>` : ''}<button type="button" class="btn primary" data-act="send">${esc(button)}</button>`,
  }, {
    send: async ({ close, card }) => {
      const send = card.querySelector('[data-act="send"]'), error = card.querySelector('.dialog-error');
      if (off(send)) return;
      const request = text((card.querySelector('.blk-ask__wish input')?.value || '').trim());
      const same = attempt?.text === request, clientId = same ? attempt.clientId : crypto.randomUUID();
      const free = busy(send);
      error.hidden = true;
      const { status: result, clientId: key } = await dispatchRequest(request, chat, clientId, same ? null : attempt?.clientId);
      if (result === 'sent') { tick(send); return setTimeout(() => close(true), ms(520)); }
      attempt = result === 'failed' ? { text: request, clientId: key } : null;
      free();
      error.hidden = false;
      error.textContent = result === 'moved' ? moved() : failed();
    },
  }, host);
  ctl.card.querySelector('.blk-ask__wish input')?.addEventListener('keydown', event => { if (event.key === 'Enter' && !composing(event)) { event.preventDefault(); ctl.card.querySelector('[data-act="send"]').click(); } });
  own?.(ctl.card);
  return ctl;
}
// Buy sends at once. A second click while the first is on its way sends nothing (no second pay card);
// after a failure the next click retries the same request with the same key.
const buying = new Map(); // chat + text -> { clientId, busy }
/** Sends a card's request at once to the chat `chat` it came from. `button` shows that it is on its way and that it arrived. */
export async function sendNow(text, chat, button = null) {
  const key = `${chat}\n${text}`, entry = buying.get(key) || { clientId: crypto.randomUUID(), busy: false };
  if (entry.busy) return;
  entry.busy = true; buying.set(key, entry);
  const place = button?.matches('.btn') ? placeOf(button) : null;
  if (place) { asked.set(place, { state: 'busy', free: new Map() }); showAsked(place, button); }
  const { status: result, clientId } = await dispatchRequest(text, chat, entry.clientId).catch(() => ({ status: 'failed', clientId: entry.clientId }));
  if (result === 'sent') buying.delete(key); else Object.assign(entry, { busy: false, clientId });
  if (result !== 'sent') toast(result === 'moved' ? moved() : failed(), true);
  const own = asked.get(place);
  if (!own) return;
  const done = () => { own.free.forEach(free => free()); if (asked.get(place) === own) asked.delete(place); };
  if (result !== 'sent') return done();
  own.state = 'sent';
  askedButtons(place).forEach(one => showAsked(place, one));
  setTimeout(done, 1600);
}
/** Opens a dialog (product page, hotel, place), hydrated and wired to `handlers` ({ act: fn }). */
export function openDialog(options, handlers = {}, host) {
  const ctl = modal(options);
  // The shared dialog sits outside the chat and needs its Orbi's paired colours.
  if (host) {
    const style = getComputedStyle(host);
    for (const prop of ['--accent', '--accent-foreground', '--bubble-bg', '--on-bubble']) {
      const value = style.getPropertyValue(prop).trim();
      if (value) ctl.card.style.setProperty(prop, value);
    }
  }
  hydrate(ctl.card);
  ctl.card.addEventListener('click', event => {
    const button = event.target.closest('[data-act]');
    if (button && ctl.card.contains(button)) handlers[button.dataset.act]?.(ctl);
  });
  return ctl;
}

// ---------------------------------------------------------------- the registry (looked up when called: the type files import this one)
const drawer = type => ({ ...SHOP, ...FLIGHTS, ...TRAVEL, ...DAY, ...CALENDAR })[type];
const actor = type => ({ ...SHOP_ACT, ...FLIGHTS_ACT, ...TRAVEL_ACT, ...DAY_ACT, ...CALENDAR_ACT })[type];
export const BLOCK_TYPES = () => Object.keys({ ...SHOP, ...FLIGHTS, ...TRAVEL, ...DAY, ...CALENDAR });

const views = new Map();
/** The client-only state of one block: the card's own start view, then what the user changed. A new `rev` (the card was updated or replaced) starts over, so an old pick never points past a shorter list. */
export function viewOf(id, card) {
  const key = String(id);
  if (!views.has(key) || views.get(key).rev !== card.rev) views.set(key, { rev: card.rev, step: 0, pick: {}, open: {}, ...structuredClone(card.view || {}) });
  return views.get(key);
}
export const forgetViews = () => { views.clear(); asked.clear(); };

const unavailable = () => `<span class="blk-sub">${t('Diese Karte lässt sich nicht anzeigen.', 'This card cannot be shown.')}</span>`;
const NONE = id => `<div class="blk blk--none"${id == null ? '' : ` data-message-id="${esc(id)}"`}>${unavailable()}</div>`;
function inner(card, id) {
  try { return drawer(card.type)(card, viewOf(id, card), id); } catch { return unavailable(); }
}
const keyOf = (id, i) => (i ? `${id}:${i}` : String(id));
function one(card, id, i) {
  if (card?.kind !== 'block' || card.v !== VERSION || typeof drawer(card.type) !== 'function') return NONE(id);
  return `<div class="blk blk--${esc(card.type)}" data-block data-message-id="${esc(id)}"${i ? ` data-card="${i}"` : ''}>${inner(card, keyOf(id, i))}</div>`;
}
/** The cards of a stack as they are drawn: all its calendars are one card (blocks-calendar.js), the places of the others are `null`. */
const drawn = new WeakMap();
function cardsOf(stack) {
  if (!drawn.has(stack)) drawn.set(stack, joinCalendars(stack.cards));
  return drawn.get(stack);
}
/** The cards at the places `run` of `cards`: one alone as itself, several as a stack. */
const group = (cards, run, id) => (run.length > 1 ? `<div class="blk-stack" role="group" aria-label="${run.length} ${t('Karten', 'cards')}">${run.map((i, at) => { const html = one(cards[i], id, i); return at && cards[run[at - 1]].type === cards[i].type ? html.replace('class="blk ', 'class="blk blk--again ') : html; }).join('')}</div>` : one(cards[run[0]], id, run[0]));
/** The HTML of a block message's card, or of every card of a stack, one under the other. The text of the message is drawn by the chat (the fallback). */
export function blockHtml(message) {
  const card = message.card;
  if (card?.kind === 'stack' && Array.isArray(card.cards)) { const cards = cardsOf(card); return group(cards, [...cards.keys()].filter(i => cards[i]), message.id); }
  return one(card, message.id, 0);
}
/**
 * The cards of a block message in parts, for the chat: a card with `afterText` (the Orbi's text under it, `botctl show
 * --text-after`) ends its part, so the chat draws that text before the next card. Each part is `{ html, after }`; without
 * any `afterText` there is one part with the HTML of blockHtml(). Every card keeps its index (data-card), so state and
 * actions stay the same.
 */
export function blockParts(message) {
  const card = message.card;
  const afterOf = c => (typeof c?.afterText === 'string' ? c.afterText.trim() : '');
  if (card?.kind !== 'stack' || !Array.isArray(card.cards)) return [{ html: one(card, message.id, 0), after: afterOf(card) }];
  const parts = [], cards = cardsOf(card);
  let run = [];
  const close = after => { parts.push({ html: group(cards, run, message.id), after }); run = []; };
  cards.forEach((c, i) => {
    if (!c) return;
    run.push(i);
    if (afterOf(c)) close(afterOf(c));
  });
  if (run.length) close('');
  return parts;
}
/** The card a block host draws and the key of its client state: `block` is a card or a function (message id → card). */
function at(host, block) {
  const id = host.dataset.messageId, i = Number(host.dataset.card) || 0;
  let card = typeof block === 'function' ? block(id) : block;
  if (card?.kind === 'stack') card = Array.isArray(card.cards) ? cardsOf(card)[i] : null;
  return { key: keyOf(id, i), card };
}
/** Draws one card into a host element (gallery, tests, local redraws). */
export function renderBlock(host, card, id) {
  host.innerHTML = inner(card, id);
  hydrate(host, () => card);
}

// ---------------------------------------------------------------- hydrate: data-* → custom properties (the CSP blocks style="")
const finite = value => value !== '' && Number.isFinite(Number(value));
/** Only the gallery (its frames open /?s=…) lets a card start on its page; the server refuses `view.page`, so a real card never does. */
const galleryPages = () => new URLSearchParams(globalThis.location?.search).has('s');
/**
 * Sets --c, --l, --r and --w from data-c, data-l, data-r and data-w, only for valid values, and draws the maps (core/map-view.js).
 * With `lookup` (message id → card), in the gallery, a product row or hotel row that starts on its page opens it once.
 */
export function hydrate(root, lookup) {
  if (!root) return;
  const SELECTOR = '[data-c],[data-l],[data-r],[data-w]';
  const all = el => [...(el.matches?.(SELECTOR) ? [el] : []), ...el.querySelectorAll(SELECTOR)];
  for (const el of all(root)) {
    const { c, l, r, w } = el.dataset;
    if (c !== undefined && HEX.test(c)) el.style.setProperty('--c', c);
    for (const [value, prop] of [[l, '--l'], [r, '--r'], [w, '--w']]) {
      if (value !== undefined && finite(value)) el.style.setProperty(prop, `${Math.min(100, Math.max(0, Number(value)))}%`);
    }
    if (w !== undefined && finite(w)) el.style.setProperty('--share', String(Math.min(100, Math.max(0, Number(w))) / 100)); // the same share as a number, for a way to travel
  }
  if (asked.size) for (const button of root.querySelectorAll('.btn')) showAsked(placeOf(button), button);
  wholePictures(root);
  drawMaps(root);
  drawProducts(root);
  if (!lookup || !galleryPages()) return;
  for (const host of root.querySelectorAll('.blk[data-block][data-message-id]')) {
    const { key: id, card } = at(host, lookup);
    if (card?.kind !== 'block') continue;
    const view = viewOf(id, card);
    if (view.page == null || view.pageShown) continue;
    view.pageShown = true;
    const chat = chatOf(host);
    actor(card.type)?.({ card, view, host, id, page: view.page, ask: spec => ask(spec, host, chat), send: (text, button) => sendNow(text, chat, button), redraw: () => redraw(host, card, id) });
  }
}
/**
 * What a redraw moves. An element with data-flip="key" glides from its old place in the card to the new one (with data-flip-size
 * also from its old size, with data-flip-grow it uncovers what it gained below), a new one fades in; data-roll lets a changed
 * text roll in. A row that opens or closes (data-flip-fold inside it) takes the rows below along: its "shell" grows with it, its
 * details unfold, and what is gone folds up again. A list that turns to another page (data-flip-turn) slides in and pushes the old one out.
 * What is gone fades out where it stood (data-flip-leave), and a part with data-flip-height becomes longer or shorter step by step.
 * A card that grows uncovers its new part. Everything is measured inside the card, so a chat that scrolls meanwhile changes
 * nothing, and from where it is drawn right now.
 */
function glide(host, draw) {
  const frame = () => host.querySelector('.blk-card') || host;
  const look = () => {
    const own = frame().getBoundingClientRect();
    return { h: own.height, at: new Map([...host.querySelectorAll('[data-flip]')].map(el => {
      const r = el.getBoundingClientRect(), style = 'flipFold' in el.dataset ? getComputedStyle(el) : null;
      return [el.dataset.flip, { el, x: r.left - own.left, y: r.top - own.top, w: r.width, h: r.height, ...(style ? { row: el.parentElement.closest('[data-flip]')?.dataset.flip, clip: style.clipPath, opacity: style.opacity } : {}) }];
    })), said: new Map([...host.querySelectorAll('[data-roll]')].map(el => [el.dataset.roll, el.textContent])) };
  };
  if (reducedMotion() || !host.querySelector('[data-flip], [data-roll]')) return draw();
  const before = look();
  draw();
  const after = look(), card = frame(), options = { duration: ms(280), easing: curve('orbit-ease-out') }, grown = after.h - before.h;
  let turned = false;
  // data-flip-height: this part changes its height step by step, so the chat below goes along instead of jumping.
  const soft = [...after.at].find(([key, to]) => 'flipHeight' in to.el.dataset && before.at.has(key) && Math.abs(before.at.get(key).h - to.h) > .5);
  if (soft) soft[1].el.animate({ height: [`${before.at.get(soft[0]).h}px`, `${soft[1].h}px`] }, options);
  const moved = new Map(); // how far each element moves, so one inside another moves only by the rest
  for (const [key, to] of after.at) {
    const from = before.at.get(key), was = before.at.get(to.row);
    if (to.row) { if (was) fold(to.el, from || { h: was.h, opacity: 0, clip: SHUT }, { h: to.h, opacity: 1, clip: OPEN }, options); continue; }
    if (!from && to.el.closest('[data-flip-turn]')) continue; // comes in with its page
    if (!from) { to.el.animate({ opacity: [0, 1] }, { duration: ms(200), easing: 'ease' }); continue; }
    const x = from.x - to.x, y = from.y - to.y, around = moved.get(to.el.parentElement?.closest('[data-flip]')) || { x: 0, y: 0 };
    // From below the new edge of a card that became shorter nothing can glide in: it comes in at its place, once the rows
    // that move up have passed.
    if (!soft && y - around.y > .5 && from.y + to.h > after.h + 1) { moved.set(to.el, { x, y }); to.el.animate([{ opacity: 0, translate: '0 8px' }, { opacity: 0, offset: .35 }, { opacity: 1, translate: '0 0' }], options); continue; }
    moved.set(to.el, { x, y });
    if (to.el.dataset.flipTurn) { turn(from.el, to.el, options); turned = true; }
    if ('flipGrow' in to.el.dataset && to.h - from.h > .5) to.el.animate({ clipPath: [`inset(0 -20px ${to.h - from.h}px -20px)`, 'inset(0 -20px 0 -20px)'] }, options);
    const sized = to.el.hasAttribute('data-flip-size') && (Math.abs(from.w - to.w) > .5 || Math.abs(from.h - to.h) > .5);
    if (!sized && Math.abs(x - around.x) < .5 && Math.abs(y - around.y) < .5) continue;
    to.el.animate({ translate: [`${x - around.x}px ${y - around.y}px`, '0 0'], ...(sized ? { width: [`${from.w}px`, `${to.w}px`], height: [`${from.h}px`, `${to.h}px`] } : {}) }, options);
  }
  for (const [key, from] of before.at) {
    const row = !after.at.has(key) && after.at.get(from.row);
    if (!row) { if (!turned && !after.at.has(key) && 'flipLeave' in from.el.dataset) leave(card, from); continue; }
    const { el } = from;
    el.classList.add('is-leaving'); el.setAttribute('aria-hidden', 'true');
    if (el.dataset.flipFold !== 'shell') el.style.top = `${row.h}px`;
    row.el.prepend(el);
    const closing = fold(el, from, { h: row.h, opacity: 0, clip: SHUT }, { ...options, fill: 'forwards' });
    if (closing) closing.finished.then(() => el.remove(), () => {}); else el.remove(); // a tap so quick that it had not opened yet
  }
  for (const el of host.querySelectorAll('[data-roll]')) {
    if (before.said.has(el.dataset.roll) && before.said.get(el.dataset.roll) !== el.textContent) el.animate({ opacity: [0, 1], translate: ['0 .5em', '0 0'] }, options);
  }
  if (Math.abs(grown) < 1 && !turned) return;
  const round = getComputedStyle(card).borderBottomLeftRadius;
  card.classList.add('is-gliding');
  card.animate({ clipPath: [`inset(0 0 ${soft ? 0 : Math.max(0, grown)}px 0 round ${round})`, `inset(0 0 0 0 round ${round})`] }, options).finished.catch(() => {}).then(() => card.classList.remove('is-gliding'));
}
/** Two pages side by side: the old one leaves to the left for the next page (to the right on the way back) while the new one
 *  follows. The old one is only a picture then: nothing in it can be found or used. */
function turn(old, list, options) {
  const page = list.firstElementChild, way = list.dataset.flipTurn === 'next' ? 1 : -1;
  for (const el of [old, ...old.querySelectorAll('*')]) for (const name of Object.keys(el.dataset)) delete el.dataset[name];
  for (const button of old.querySelectorAll('button')) { const plain = document.createElement('div'); plain.className = button.className; plain.append(...button.childNodes); button.replaceWith(plain); }
  old.classList.add('is-leaving'); old.setAttribute('aria-hidden', 'true');
  list.append(old);
  const far = `calc(${way * 100}% + ${way * 12}px) 0`, away = `calc(${-way * 100}% - ${way * 12}px) 0`;
  page.animate({ translate: [far, '0 0'] }, options);
  old.animate({ translate: ['0 0', away] }, { ...options, fill: 'forwards' }).finished.then(() => old.remove(), () => {});
}
/** What is gone (data-flip-leave) fades out where it stood, instead of being cut away in one frame. */
function leave(card, { el, x, y, w, h }) {
  for (const name of Object.keys(el.dataset)) if (name !== 'c') delete el.dataset[name];
  el.classList.add('is-leaving'); el.setAttribute('aria-hidden', 'true');
  Object.assign(el.style, { position: 'absolute', left: `${x}px`, top: `${y}px`, width: `${w}px`, height: `${h}px`, pointerEvents: 'none' });
  card.append(el);
  el.animate({ opacity: [1, 0] }, { duration: ms(90), easing: 'ease', fill: 'forwards' }).finished.then(() => el.remove(), () => {});
}
const OPEN = 'inset(0 0 0 0)', SHUT = 'inset(0 0 100% 0)';
/** One part of a row that opens or closes: the shell changes its height, the details are uncovered from the top. */
function fold(el, from, to, options) {
  const shell = el.dataset.flipFold === 'shell', clip = from.clip === 'none' ? OPEN : from.clip;
  if (Number(from.opacity) === to.opacity && (shell ? Math.abs(from.h - to.h) < .5 : clip === to.clip)) return null;
  return el.animate({ opacity: [from.opacity, to.opacity], ...(shell ? { height: [`${from.h}px`, `${to.h}px`] } : { clipPath: [clip, to.clip] }) }, options);
}
/** A redraw replaces the card's buttons: the focus goes on to the same button in the new card (same data-* attributes,
 *  same position), else to the chosen tab or the first button, so a keyboard user is never dropped on the page body. */
function redraw(host, card, id) {
  const active = host.contains(document.activeElement) && document.activeElement.matches('button') ? document.activeElement : null;
  const selector = active && `button${[...active.attributes].filter(a => a.name.startsWith('data-') && !a.name.startsWith('data-flip')).map(a => `[${a.name}="${CSS.escape(a.value)}"]`).join('')}`;
  const index = active ? [...host.querySelectorAll(selector)].indexOf(active) : -1;
  settled(host);
  glide(host, () => { host.innerHTML = inner(card, id); hydrate(host); });
  if (!active) return;
  const same = host.querySelectorAll(selector), own = same[index] || same[0];
  // The last "minus" turns itself off: the button beside it takes the focus.
  const next = own?.disabled ? own.parentElement.querySelector('button:not(:disabled)') : own;
  (next || host.querySelector('[aria-selected="true"]') || host.querySelector('button:not(:disabled)'))?.focus({ preventScroll: true });
}
/** A card the user changes has arrived: its rows do not come in once more (chat.js .is-new). */
const settled = host => host.closest('.is-new')?.classList.remove('is-new');

/** The button of entry `i` in a card's list; the small cards on a map carry the same number. */
const entry = i => `:is(.blk-grid, .blk-list) [data-open${i == null ? '' : `="${i}"`}]`;

/** Adds the entries a "Alle N zeigen" tap uncovered to the list that is already there, instead of drawing the whole card
 *  again: the pictures shown so far stay as they are (no flash, no jump). Falls back to a redraw for an unknown layout. */
function grow(host, card, id, before) {
  settled(host);
  const item = el => el?.closest('.blk-grid > *, .blk-list > *');
  const list = item(host.querySelector(entry(0)))?.parentElement;
  const next = document.createElement('div');
  next.innerHTML = inner(card, id);
  const added = [...next.querySelectorAll(entry())].slice(before).map(item);
  if (!list || added.some(el => !el)) return redraw(host, card, id);
  hydrate(next);
  const more = next.querySelector('.blk-all'), old = host.querySelector('.blk-all');
  if (old?.parentElement === list) { old.remove(); list.append(...added, ...(more ? [more] : [])); } // in the row itself: stays at its end
  else { list.append(...added); if (more) old?.replaceWith(more); else old?.remove(); }
  drawProducts(host); // what is in the cart, and the arrows of the longer row
}

// ---------------------------------------------------------------- wire: one delegated click handler
/**
 * `block` is a card or a function (message id → card). `onAction({type, …})` is for what the app does itself
 * (cart +/-); it is optional and does nothing until a track wires it.
 */
export function wire(root, block, onAction) {
  // What is typed into a card (the table note) survives a redraw of the chat: it is kept in the view.
  root.addEventListener('input', event => {
    const field = event.target.closest?.('.blk-note__in');
    const host = field?.closest('.blk[data-block][data-message-id]');
    const { key, card } = host ? at(host, block) : {};
    if (card?.kind === 'block') viewOf(key, card).note = field.value;
  });
  root.addEventListener('click', event => {
    const button = event.target.closest('button');
    const host = button?.closest('.blk[data-block][data-message-id]');
    if (!button || !host || !root.contains(host) || off(button)) return;
    if (event.detail > 1 && button.dataset.book) return; // the second tap of two on "Weiter", which stood at the same place
    const { key: id, card } = at(host, block);
    if (card?.kind !== 'block') return;
    const chat = chatOf(host); // taken now: a dialog this click opens may outlive a switch to another chat
    if (button.dataset.say) return sendNow(button.dataset.say, chat, button);
    if (button.dataset.all) {
      // Show the next entries; the keyboard lands on the first one that was hidden.
      const view = viewOf(id, card), before = shownOf(card.items || [], view).length;
      view.count = (view.count || FIRST) + STEP;
      grow(host, card, id, before);
      return host.querySelector(entry(before))?.focus({ preventScroll: true });
    }
    // redrawAll: a choice that holds for every card of this type (the weather unit) shows in all of them at once.
    const redrawAll = () => {
      for (const other of root.querySelectorAll('.blk[data-block][data-message-id]')) {
        const { key, card: drawn } = at(other, block);
        if (drawn?.kind === 'block' && drawn.type === card.type) redraw(other, drawn, key);
      }
    };
    actor(card.type)?.({ card, view: viewOf(id, card), host, id, button, d: button.dataset, ask: spec => ask(spec, host, chat), send: (text, own = button) => sendNow(text, chat, own), onAction, redraw: () => redraw(host, card, id), redrawAll });
  });
}
