// The cart of a chat, as the app knows it. The server owns it (GET/POST/PATCH/DELETE /api/bots/{id}/cart); chat.js loads it, hands
// it in with setCart() and does every change (`act`, see blocks.js wire). What the user does shows at once: a change lies over
// what the server said last until it has answered, and is gone again when it did not work.
// Here is what is in it, its sums and its rows; the page of the cart, its pill and the flight into it are in cart-window.js.
import { esc, ms, reducedMotion } from './ui.js';
import { t } from './i18n.js';
import { svg } from './icons.js';
import { safeUrl, shopOf } from './blocks.js';
import { logoHtml } from './brand-logos.js';
import { fare } from './blocks-flights.js';
import { photo } from './product-photo.js';

// chat key → { items: what the server said, adds: page → product on its way in, wishes: row → quantity on its way, asking: rows
// whose change runs, emptied: the cart is being emptied, view: what is shown }
const carts = new Map();
const listeners = new Set();
const stateOf = chat => {
  if (!carts.has(chat)) carts.set(chat, { items: [], adds: new Map(), wishes: new Map(), asking: new Set(), emptied: false, view: null });
  return carts.get(chat);
};
/** What a row is: the same page and variant stay one row, also when the server gives it another number. */
export const keyOf = item => (item.url ? `${item.url}\n${item.variant || ''}` : `#${item.id}`);
/** The quantity as a whole number from 1 to 99 (the server checks the same), so it can be printed and counted as it is. */
export const qtyOf = p => Math.min(99, Math.max(1, Math.trunc(Number(p.qty)) || 1));

/** What the server said, with everything on its way laid over it. */
function shown({ items, adds, wishes, emptied }) {
  if (emptied) return [];
  let list = items;
  for (const { line } of adds.values()) {
    const { shop, unitCents, currency } = line;
    // Another shop of the same product takes the place of the one before, as on the server; another variant does not.
    const same = item => item.url === line.url && (!line.variant || item.variant === line.variant);
    list = list.some(same) ? list.map(item => (same(item) ? { ...item, shop, unitCents, currency } : item)) : [...list, line];
  }
  return list.map(item => ({ ...item, qty: wishes.get(keyOf(item)) ?? qtyOf(item) })).filter(item => item.qty > 0);
}
function tell(chat, state) {
  const items = shown(state);
  state.view = { items, pieces: items.reduce((n, item) => n + item.qty, 0), total: sumOf(items) };
  if (carts.get(chat) === state) for (const listen of [...listeners]) listen(chat);
}
/** { items, pieces, total }, or null before the server said anything. */
export const cartOf = chat => carts.get(chat)?.view || null;
/** What the server says is in the cart; `null` forgets the chat. */
export function setCart(chat, cart) {
  if (!cart) carts.delete(chat);
  const state = stateOf(chat);
  state.items = Array.isArray(cart?.items) ? cart.items : [];
  tell(chat, state);
}
/** Asks the server for the cart (`ask()` resolves to it) and takes the answer only if the server has said nothing meanwhile: its
 *  news arrive on their own, in order, and an answer that comes late is older than what they said. */
export async function askCart(chat, ask) {
  const before = carts.get(chat)?.items, cart = await ask();
  if (carts.get(chat)?.items === before) setCart(chat, cart);
}
/** Calls `listen(chat)` after every change; the answer ends that. */
export const onCart = listen => { listeners.add(listen); return () => listeners.delete(listen); };
/** The row of a product; with `shop` only from that shop, with `variant` only in that variant. */
export const lineOf = (chat, url, shop, variant) => (url && cartOf(chat)?.items.find(item => item.url === url && (shop == null || item.shop === shop) && (variant == null || (item.variant || '') === variant))) || null;

/** Changes how many of a row there are (0 takes it out). Quick steps in a row become one request after the other, each with the latest number. */
export async function setQty(chat, item, qty, act) {
  const state = stateOf(chat), key = keyOf(item);
  state.wishes.set(key, Math.min(99, Math.max(0, qty))); tell(chat, state);
  if (state.asking.has(key)) return; // the running one takes it along
  state.asking.add(key);
  for (;;) {
    const add = state.adds.get(key);
    if (add) await add.done; // it needs its number first
    const want = state.wishes.get(key), there = state.items.find(one => keyOf(one) === key);
    if (!there || qtyOf(there) === want) break;
    if (!await act({ type: 'cartQty', chat, item: there.id, qty: want }) || state.wishes.get(key) === want) break;
  }
  state.asking.delete(key); state.wishes.delete(key); tell(chat, state);
}
/** Puts a product in. `line` is its row until the server has it, `ask()` tells the server and resolves to whether it worked. */
export async function putIn(chat, line, ask) {
  const state = stateOf(chat), key = keyOf(line);
  if (state.adds.has(key)) return; // also from the same product drawn anew
  const add = { line: { id: '', qty: 1, variant: '', ...line }, done: Promise.resolve(ask()).catch(() => {}) };
  state.adds.set(key, add); tell(chat, state);
  await add.done;
  state.adds.delete(key); tell(chat, state);
}
export async function emptyCart(chat, act) {
  const state = stateOf(chat);
  state.emptied = true; tell(chat, state);
  await act({ type: 'cartClear', chat });
  state.emptied = false; tell(chat, state);
}

/** Whether an item can go into the cart: it has its page and one fixed price (not "ab 44 €"), as the server asks. */
export const sells = (p, price = p.price) => { const fixed = safeUrl(p.url) && fare(price); return !!fixed && !fixed.extra; };
const SIGNS = { EUR: '€', USD: '$', GBP: '£' }, CODES = { '€': 'EUR', $: 'USD', '£': 'GBP' };
/** A price as it stands on a card, as the cart counts it. */
export const centsOf = price => { const { cents, currency } = fare(price); return { unitCents: cents, currency: CODES[currency] || currency }; };
const amount = (cents, currency = 'EUR') => { const n = (cents / 100).toFixed(2); return currency === 'EUR' ? t(`${n.replace('.', ',')} €`, `€${n}`) : `${n.replace('.', t(',', '.'))} ${SIGNS[currency] || currency}`; };
/** What rows cost together, written like the prices beside them. Two currencies are never added up: each has its own sum. */
export function sumOf(items) {
  const sums = new Map();
  for (const { unitCents, currency = 'EUR', qty } of items) sums.set(currency, (sums.get(currency) || 0) + unitCents * qty);
  return [...sums].map(([currency, cents]) => amount(cents, currency)).join(' + ');
}
export const piecesText = n => t(`${n} Artikel`, n === 1 ? '1 item' : `${n} items`);
export const orderText = () => t('Bereite die Bestellung aus meinem Warenkorb vor.', 'Prepare the order from my cart.');

// ---------------------------------------------------------------- markup: the shops with their rows, on the page of the cart and on its card in the chat
const logo = (p, cls) => logoHtml(shopOf(p.shop, p.url), { cls, letter: String(p.shop).slice(0, 1), color: p.color });
const lessName = (qty, name) => `${qty > 1 ? t('Weniger', 'Decrease quantity') : t('Entfernen', 'Remove')} · ${name}`;
/** [− 2 +]; at one the minus is a bin. `i` is the place in the card, for the block in the chat. */
export const stepsHtml = (name, qty, i = 0) => `<span class="blk-qty cart-steps" role="group" aria-label="${t('Menge', 'Quantity')} · ${esc(name)}"><button type="button" class="blk-qty__b cart-steps__less" aria-label="${esc(lessName(qty, name))}" data-q="${i}:-1"${qty > 1 ? '' : ' data-bin'}>${svg('minus', 14)}${svg('trash', 14)}</button><output aria-live="off">${qty}</output><button type="button" class="blk-qty__b" aria-label="${t('Mehr', 'Increase quantity')} · ${esc(name)}" data-q="${i}:1"${qty >= 99 ? ' disabled' : ''}>${svg('plus', 14)}</button></span>`;
/** For so long a bin that just came under the pointer takes no tap: the second one of a double click meant the minus. */
const CALM = 450;
const calm = new WeakMap(); // steps → until when
export const calmSteps = steps => { calm.set(steps, performance.now() + CALM); };
/** Shows another quantity in the same steps: the pressed button stays, so does its focus. */
export function paintSteps(steps, name, qty) {
  const [less, more] = steps.querySelectorAll('.blk-qty__b'), bin = qty <= 1;
  if (bin && !less.hasAttribute('data-bin')) calmSteps(steps);
  less.toggleAttribute('data-bin', bin); less.setAttribute('aria-label', lessName(qty, name));
  more.disabled = qty >= 99;
  roll(steps.querySelector('output'), String(qty));
}
/** What a tap on the steps means: -1, 1, or 0 for one that does not count. */
export function stepOf(button) {
  const by = Number(button.dataset.q.split(':')[1]);
  return by < 0 && button.hasAttribute('data-bin') && performance.now() < (calm.get(button.parentElement) || 0) ? 0 : by;
}
const rowHtml = (p, i) => `<li class="cart-row" data-row="${esc(keyOf(p))}">${photo(p.image, 'cart-row__img', { fallback: logo(p, 'blk-logo') })}<div class="cart-row__text"><b title="${esc(p.name)}">${esc(p.name)}</b><span class="cart-row__cost"><span class="blk-money">${amount(p.unitCents, p.currency)}</span>${p.variant ? ` <span class="cart-row__kind">${esc(p.variant)}</span>` : ''}</span></div>${stepsHtml(p.name, p.qty, i)}</li>`;
const SITE = /^(?:[a-z0-9-]+\.)+[a-z]{2,}$/;
const siteName = site => { const parts = site.split('.').slice(0, -1); return parts.length > 1 && /^(?:co|com)$/.test(parts.at(-1)) ? parts.at(-2) : parts.at(-1); };
/** The rows of a cart, shop by shop: [{ shop, rows, html, sum }]. One shop comes under several names ("21run.com" and "21run"): a name joins the
 *  site called like it. Two sites stay two shops (amazon.de, amazon.com). `shop` is the key; the name above the rows is a name before it is an address. */
export function shopsOf(items) {
  const shops = new Map();
  const nameOf = p => p.shop || (URL.canParse(p.url) ? new URL(p.url).hostname.replace(/^www\./, '') : ''); // without a name its site says who it is
  const plain = name => name.trim().toLowerCase().replace(/^www\./, '');
  const sites = new Set(items.map(p => plain(nameOf(p))).filter(name => SITE.test(name))), alike = key => [...sites].filter(site => siteName(site) === key).length;
  const shopOf = name => { const key = plain(name); return SITE.test(key) && alike(siteName(key)) === 1 ? siteName(key) : key; };
  items.forEach((p, i) => { const name = nameOf(p), shop = shopOf(name); if (!shops.has(shop)) shops.set(shop, []); shops.get(shop).push({ key: keyOf(p), p, name, html: rowHtml(p, i) }); });
  return [...shops].map(([shop, rows]) => {
    const sum = sumOf(rows.map(row => row.p)), { p, name } = rows.find(row => !SITE.test(plain(row.name))) || rows[0];
    return { shop, name, rows, sum, html: `<li class="cart-shop" data-shop="${esc(shop)}"><div class="cart-shop__head">${logo(p, 'blk-fav')}<b title="${esc(name)}">${esc(name)}</b><span class="cart-shop__sum">${sum}</span></div><ul>${rows.map(row => row.html).join('')}</ul></li>` };
  });
}

/** A text with a number that changed: only the figures that are different roll, up for more and down for less. */
export function roll(el, text) {
  const was = el?.textContent;
  if (!el || was === text) return;
  clearTimeout(el._rolled);
  if (!was || reducedMotion()) { el.textContent = text; return; }
  const size = value => Number(value.replace(/\D/g, '')), now = [...text], old = [...was], shift = old.length - now.length;
  el.classList.toggle('rolls-down', size(text) < size(was));
  el.innerHTML = now.map((c, i) => (c === old[i + shift] ? esc(c) : `<span class="roll" data-was="${esc(old[i + shift] ?? '')}">${esc(c)}</span>`)).join('');
  el._rolled = setTimeout(() => { el.textContent = text; }, ms(320));
}
