// Shopping blocks: products as tiles with their window (core/product-window.js), cart (core/cart.js, core/cart-window.js), data table (grid) and order with
// its parcel bar.
// Drawn from the data of a block card; see core/blocks.js for the rules (CSP, escaping, requests).
import { curve, esc, ms, reducedMotion } from './ui.js';
import { t } from './i18n.js';
import { paysSelf } from './app.js';
import { svg } from './icons.js';
import { chatOf, fav, head, moreButton, safeUrl, SHOP_KINDS, shopOf, shownOf, stars } from './blocks.js';
import { fare } from './blocks-flights.js';
import { picturesOf } from './gallery.js';
import { dressPhotos, photo } from './product-photo.js';
import { openProducts } from './product-window.js';
import { cartPrice, faceOf, goneOf, hasOptions, moreText, pickOf, traitName, urlsOf, viewOf, wishOf } from './product-variants.js';
import { cartOf, centsOf, lineOf, onCart, orderText, piecesText, putIn, qtyOf, sells, setQty, shopsOf, sumOf } from './cart.js';
import { flyToCart, openCart } from './cart-window.js';
import { logoHtml } from './brand-logos.js';

/** `send` is the card's sendNow, bound to the chat the card was used in (blocks.js), so the window cannot buy elsewhere. */
/** ", Wunsch: 42" behind a choice: what else was asked for. */
const wishText = (p, before = ', ') => (wishOf(p) ? `${before}${t('Wunsch', 'Wish')}: ${wishOf(p)}` : '');
const buy = (p, send, offer = null, pick = null) => {
  const view = hasOptions(p) ? viewOf(p, pick || pickOf(p)) : null, { shop, price } = offer || (view ? { shop: p.shop, price: view.price } : p);
  // A variant is named trait by trait, with its page; a price the shop's page does not give is left out, never guessed.
  const name = view ? `${p.name} (${p.options.map((o, i) => `${traitName(o.name)}: ${o.values[view.pick[i]]}`).join(', ')}${wishText(p)})` : wishOf(p) ? `${p.name} (${wishOf(p)})` : p.name;
  const page = view?.url ? `: ${view.url}` : '';
  return send((price ? t(`Kauf ${name} bei ${shop} für ${price}`, `Buy ${name} from ${shop} for ${price}`) : t(`Kauf ${name} bei ${shop}`, `Buy ${name} from ${shop}`)) + page);
};
/** The chosen variant when it can go into the cart or be bought as it stands; null when something is to choose first. */
const ready = p => { const view = viewOf(p, pickOf(p)); return view.complete && !view.out ? view : null; };
/** A tile carries every page its product can lie in the cart under. */
const pagesOf = p => (hasOptions(p) ? ` data-pages="${esc(urlsOf(p).join(' '))}"` : '');
const goneWord = () => t('Ausverkauft', 'Sold out');
/** What a tap on the cart button of a row puts in: this page in this variant. An open choice puts in nothing, it opens the page. */
const putsOf = p => { const view = hasOptions(p) ? ready(p) : null, label = view?.label || wishOf(p); return hasOptions(p) && !view ? '' : ` data-url="${esc(view?.url || p.url)}"${label ? ` data-variant="${esc(label)}"` : ''}`; };
/** "-31 %" when both prices are plain amounts in the same currency and the old one is higher, else ''. */
const saving = p => {
  const [now, was] = [p.price, p.was].map(fare);
  const pct = now && was && now.currency === was.currency && !now.extra && was.cents > now.cents ? Math.round((1 - now.cents / was.cents) * 100) : 0;
  return pct ? `<span class="blk-off">−${pct} %</span>` : '';
};

// ---------------------------------------------------------------- products: a row of tiles, the whole tile opens the window with everything else
/** Without a photo the picture space shows the shop's logo (or its letter), so the tile still says where it is from. */
const shopMark = p => logoHtml(shopOf(p.shop, p.url), { cls: 'blk-logo', letter: String(p.shop).slice(0, 1), color: p.color });
const BADGES = { best: () => t('Empfohlen', 'Recommended'), cheap: () => t('Günstigster', 'Cheapest'), top: () => t('Bestbewertet', 'Top rated') };
/**
 * The badges as product → badge, like those of the flights: each stands on one product at most, and a product has one at most.
 * "Empfohlen" is the one the Orbi put first. The other two have to beat it, and nothing is said where a price cannot be read
 * or only a handful of people rated.
 */
export function productBadges(all) {
  // What is sold out is no bargain, and the Orbi's tip only while one can buy it.
  const items = all.map((p, i) => ({ p, i })).filter(({ p }) => !goneOf(p));
  const found = new Map();
  if (items.length < 2) return found;
  if (items[0].i === 0) found.set(0, 'best');
  const rows = items.map(({ p, i }) => ({ i, price: fare(p.price), rating: p.reviews >= 10 ? p.rating : null }));
  if (rows.every(({ price }) => price && !price.extra && price.currency === rows[0].price.currency)) {
    const low = rows.reduce((a, b) => (b.price.cents < a.price.cents ? b : a));
    if (low.price.cents < rows[0].price.cents) found.set(low.i, 'cheap');
  }
  const rated = rows.filter(r => r.rating != null);
  if (rated.length > 1) {
    const top = rated.reduce((a, b) => (b.rating > a.rating ? b : a));
    if (top.rating > (rows[0].rating ?? 0) && !found.has(top.i)) found.set(top.i, 'top');
  }
  return found;
}
const badgeHtml = kind => (kind ? `<span class="prod-badge">${BADGES[kind]()}</span>` : '');
/** What the cart button says to a screen reader; the card may have many of the same kind. */
const addName = (name, price, on) => `${on ? t('Im Warenkorb, ansehen', 'In your cart, view it') : t('In den Warenkorb', 'Add to cart')} · ${name} · ${price}`;
const addLabel = () => `${svg('cart', 15)}<span class="prod-add__text">${t('In den Warenkorb', 'Add to cart')}</span>`;
/** Into the cart; what has no page or no fixed price is bought with a message instead (ADR 31). */
const actButton = (p, i, cls, { price } = faceOf(p)) => (goneOf(p) ? `<button type="button" class="btn ${cls}" disabled>${goneWord()}</button>`
  : sells(p, cartPrice(p)) ? `<button type="button" class="btn ${cls}" data-add="${i}"${putsOf(p)} data-name="${esc(`${p.name} · ${price}`)}" aria-label="${esc(addName(p.name, price, false))}">${addLabel()}</button>`
  : `<button type="button" class="btn ${cls}" data-buy="${i}" aria-label="${t('Kaufen', 'Buy')} · ${esc(p.name)} · ${esc(p.shop)} · ${esc(price)}">${t('Kaufen', 'Buy')}</button>`);
const moreHtml = p => (goneOf(p) ? `<span class="prod-more">${goneWord()}</span>` : hasOptions(p) ? `<span class="prod-more">${esc(moreText(p) + wishText(p, ' · '))}</span>` : wishOf(p) ? `<span class="prod-more">${esc(wishOf(p))}</span>` : '');
const costOf = p => `<b class="prod-price">${esc(p.price)}</b>${p.was ? ` <s>${esc(p.was)}</s>` : ''}`;
/** What sets a product apart, short enough to be read whole on its tile: its first features, else the Orbi's words, its kind or brand. */
const factsOf = p => {
  // The tile counts the choice itself ("4 Farben"): the same words of the Orbi would stand right above it once more.
  const more = goneOf(p) ? '' : moreText(p).replace(/^\d+ /, '').toLowerCase(), told = text => more && text.replace(/^\d+ /, '').toLowerCase() === more;
  const list = (p.features || []).filter(text => !told(text)).slice(0, 2);
  const said = list.map(text => `<span class="blk-prod__fact">${esc(text)}</span>`).join('') || esc(p.note || p.kind || p.brand || '');
  return said && `<span class="blk-prod__why">${said}</span>`;
};
/** A name this long takes two lines on a tile; then all names of the row keep two, so the prices stand in one line. */
const LONG_NAME = 20;
function products(card, view) {
  const { items } = card, photos = items.some(p => picturesOf(p).length), shown = shownOf(items, view), badges = productBadges(items.map(faceOf));
  /** The whole tile is one button: its photo with its badge, its name, what it costs and how it is rated, what sets it apart, the shop. */
  const tile = (p, i) => { const facts = factsOf(p), face = faceOf(p); return `<div class="blk-prod" role="listitem"${sells(p, cartPrice(p)) ? ` data-url="${esc(p.url)}"${pagesOf(p)}` : ''}><button type="button" class="blk-prod__open" data-open="${i}" aria-label="${esc(p.name)} · ${esc(p.shop)} · ${esc(face.price)}${goneOf(p) ? ` · ${goneWord()}` : ''}" title="${esc(p.name)}">
      <span class="blk-prod__pic">${photo(picturesOf(p)[0], 'blk-prod__img', { fallback: shopMark(p), lazy: i > 3 })}${badgeHtml(badges.get(i))}<span class="prod-tick" aria-hidden="true" hidden>${svg('check', 11)}${t('Im Korb', 'In cart')}</span></span>
      <span class="blk-prod__text"><span class="blk-prod__name">${esc(p.name)}</span><span class="blk-prod__cost"><span class="blk-prod__note">${costOf(face)}</span>${p.rating != null ? stars(p.rating) : ''}</span>${facts}${moreHtml(p)}<span class="blk-shop">${fav(p.shop, p.color, p.url)}<span class="blk-shop__name">${esc(p.shop)}</span></span></span></button></div>`; };
  /** No photo at all: a list to read, no empty boxes. */
  const row = (p, i) => `<li class="blk-prod blk-prod--line"${sells(p, cartPrice(p)) ? ` data-url="${esc(p.url)}"${pagesOf(p)}` : ''}><button type="button" class="blk-prod__open" data-open="${i}" aria-label="${esc(t(`${p.name} ansehen`, `View ${p.name}`))} · ${esc(p.shop)} · ${esc(faceOf(p).price)}">${shopMark(p)}
      <span class="blk-prod__text"><span class="blk-prod__name" title="${esc(p.name)}">${esc(p.name)}</span><span class="blk-prod__kind">${[p.rating != null ? stars(p.rating) : '', esc(hasOptions(p) ? wishText(p, '') : wishOf(p)), esc(p.note || p.kind || p.shop)].filter(Boolean).join(' ')}</span></span><span class="blk-prod__note">${costOf(faceOf(p))}</span></button>${actButton(p, i, 'prod-add prod-add--small')}</li>`;
  // No heading over products, also on old cards: what there is to say stands in the message. A title is only read out.
  const more = moreButton(items, view), label = [card.title, `${items.length} ${t('Treffer', 'results')}`].filter(Boolean).map(esc).join(' · ');
  const body = !photos ? `<ul class="blk-list prod-list" aria-label="${label}">${shown.map(row).join('')}</ul>${more}`
    : `<div class="prod-row"><div class="blk-grid prod-strip${shown.length > 1 && shown.some(p => p.name.length > LONG_NAME) ? ' has-long' : ''}" role="list" aria-label="${label}">${shown.map(tile).join('')}${more}</div>
      <button type="button" class="mv-round prod-go" data-go="-1" tabindex="-1" aria-hidden="true" hidden>${svg('chevl', 15)}</button><button type="button" class="mv-round prod-go prod-go--next" data-go="1" tabindex="-1" aria-hidden="true" hidden>${svg('chevr', 15)}</button></div>`;
  return `<div class="blk-card prod-card${photos ? ' prod-card--tiles' : ''}" data-rev="${esc(card.rev ?? '')}">${body}</div>`;
}
/** Whether `host` still shows this version of the card: the Orbi may have replaced it (`botctl show --replace`) while its window was open. */
const isOf = (host, card) => host.querySelector('.prod-card')?.dataset.rev === String(card.rev ?? '');
const rowOf = host => host.querySelector('.prod-strip');
/** Shows on a product card what is in the cart of its chat. `moves`: it changed just now. */
function paint(host, moves = false) {
  const chat = chatOf(host), has = el => [el.dataset.url, ...(el.dataset.pages?.split(' ') || [])].some(url => lineOf(chat, url));
  for (const tile of host.querySelectorAll('.blk-prod[data-url]')) {
    const tick = tile.querySelector('.prod-tick'), on = has(tile);
    if (!tick || tick.hidden !== on) continue;
    const button = tile.querySelector('[data-open]'), said = ` · ${t('Im Warenkorb', 'In your cart')}`, label = button.getAttribute('aria-label').replace(said, '');
    tick.hidden = !on;
    button.setAttribute('aria-label', on ? label + said : label);
    if (on && moves && !reducedMotion()) tick.animate({ scale: [.4, 1], opacity: [0, 1] }, { duration: ms(260), easing: curve('orbit-ease-spring') });
  }
  for (const button of host.querySelectorAll('[data-add]')) {
    const on = !!lineOf(chat, button.dataset.url, undefined, button.dataset.variant);
    if (button.classList.contains('is-in') === on) continue;
    button.classList.toggle('is-in', on);
    button.setAttribute('aria-label', addName(button.dataset.name, '', on).replace(/ · $/, ''));
    button.innerHTML = on ? `<span class="blk-sent${moves ? '' : ' is-still'}">${svg('check', 15)}<span class="prod-add__text">${t('Im Warenkorb', 'In your cart')}</span></span>` : addLabel();
  }
}
onCart(chat => { for (const host of document.querySelectorAll('.blk--products[data-block]')) if (chatOf(host) === chat) paint(host, true); });

const wired = new WeakMap(); // row → its arrows() once its listeners are there
const places = new Map(); // "message id:card" → how far its row is scrolled: the chat draws its cards anew with every message
/** Wires the product cards below `root`: their photos, what is in the cart, and the row with its arrows; and the edges of tables. */
export function drawProducts(root) {
  dressPhotos(root);
  drawTables(root);
  const hosts = [...(root.matches?.('.blk--products') ? [root] : []), ...root.querySelectorAll('.blk--products')];
  for (const host of hosts) {
    const row = rowOf(host), key = `${host.dataset.messageId}:${host.dataset.card || 0}`;
    paint(host);
    if (!row) continue;
    if (wired.has(row)) { wired.get(row)(); continue; } // more tiles in the same row ("Alle N zeigen")
    const [back, next] = host.querySelectorAll('[data-go]');
    // The row fades out on the side where it goes on, and has its arrow there.
    const arrows = () => {
      const rest = row.scrollWidth - row.clientWidth;
      back.hidden = row.scrollLeft < 8; next.hidden = row.scrollLeft > rest - 8;
      row.classList.toggle('has-before', !back.hidden); row.classList.toggle('has-after', !next.hidden);
    };
    wired.set(row, arrows);
    if (places.get(key)) row.scrollLeft = places.get(key);
    row.addEventListener('scroll', () => { places.set(key, row.scrollLeft); arrows(); }, { passive: true });
    // The arrow keys go from one product to the next.
    row.addEventListener('keydown', event => {
      const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key], tiles = [...row.querySelectorAll('[data-open]')], to = tiles[tiles.indexOf(event.target) + step];
      if (step && to && tiles.includes(event.target)) { event.preventDefault(); to.focus({ preventScroll: true }); showTile(host, to.dataset.open, !reducedMotion()); }
    });
    new ResizeObserver(arrows).observe(row);
  }
}
/** How far the row fades out at its ends (blocks.css .prod-strip): a tile that is shown stands clear of it. */
const EDGE = 28;
/** Scrolls the row to the tile of product `i` when part of it is out of sight. */
function showTile(host, i, smooth = false) {
  const row = host && rowOf(host), tile = row?.querySelector(`[data-open="${i}"]`)?.closest('.blk-prod');
  if (!tile) return;
  const a = tile.getBoundingClientRect(), b = row.getBoundingClientRect(), by = a.left < b.left + EDGE ? a.left - b.left - EDGE : a.right > b.right - EDGE ? a.right - b.right + EDGE : 0;
  if (by) row.scrollBy({ left: by, behavior: smooth ? 'smooth' : 'auto' });
}
function productsAct({ card, d, page, send, host, onAction }) {
  const chat = chatOf(host), message = host.dataset.messageId, at = Number(host.dataset.card) || 0;
  /** The card as it is now: the chat may have drawn it anew since. */
  const now = () => (host.isConnected ? host : document.querySelector(`.blk--products[data-message-id="${CSS.escape(message)}"]${at ? `[data-card="${at}"]` : ':not([data-card])'}`));
  const act = async action => onAction?.(action);
  const cart = (ordered, back) => openCart({ host: now() || host, chat, act, ordered, back });
  /** Puts a product into the cart, without a message. `offer`: the place of the chosen shop in its list. */
  const add = (i, offer, pick) => {
    const p = card.items[i], view = hasOptions(p) ? viewOf(p, pick || pickOf(p)) : null;
    const { shop, price } = view ? { shop: p.shop, price: view.price } : p.offers?.[offer] || p;
    if (!price) return;
    const label = view ? view.label : wishOf(p);
    const line = { name: p.name, shop, url: view?.url || p.url, image: view?.image || picturesOf(p)[0], color: p.color, ...(label ? { variant: label } : {}), ...centsOf(price) };
    putIn(chat, line, () => act({ type: 'cartAdd', chat, message: Number(message), card: at, item: i, offer, url: p.url, price, ...(view ? { variant: view.pick } : {}), ...(label ? { label } : {}) }));
  };
  const open = i => {
    const badges = productBadges(card.items.map(faceOf));
    let at = i; // the product the window shows: its photo comes from its own tile and goes back there
    openProducts({ card, first: i, host, chat, add, cart, change: (item, qty) => setQty(chat, item, qty, act), buy: (p, offer, pick) => buy(p, send, offer, pick), tile: () => { const own = now(); return own && isOf(own, card) ? own.querySelector(`[data-open="${at}"] .prod-ph`) : null; }, reveal: k => { at = k; const own = now(); if (own && isOf(own, card)) showTile(own, k); }, look: (p, k) => ({ saving: saving(p), badge: badgeHtml(badges.get(k)), mark: shopMark(p) }) });
  };
  if (page != null) return card.items[page] && open(page);
  if (d?.go) {
    // On by as many whole tiles as fit, to the start of one.
    const row = rowOf(host), [a, b] = row.querySelectorAll('.blk-prod'), wide = b.offsetLeft - a.offsetLeft, fit = Math.max(1, Math.floor(row.clientWidth / wide));
    return row.scrollTo({ left: (Math.round(row.scrollLeft / wide) + Number(d.go) * fit) * wide, behavior: reducedMotion() ? 'auto' : 'smooth' });
  }
  const i = Number(d?.add ?? d?.buy ?? d?.open), p = card.items[i];
  if (!p) return;
  if (d.add == null && d.buy == null) return open(i);
  const view = hasOptions(p) ? ready(p) : null;
  if (hasOptions(p) && !view) return open(i); // something is to choose first
  if (d.buy != null) return buy(p, send);
  if (view && !view.price) return open(i); // its page says why it cannot lie in the cart
  const button = host.querySelector(`[data-add="${i}"]`);
  // The second click of a double click meant to put it in, not to look at the cart.
  if (view ? lineOf(chat, view.url, undefined, view.label) : lineOf(chat, p.url, undefined, wishOf(p) || undefined)) { if (performance.now() - (justIn.get(button) || -1000) > 450) cart(null, () => button); return; }
  justIn.set(button, performance.now());
  add(i, null);
  flyToCart(photo(null, 'cart-fly__pic', { fallback: shopMark(p) }), button, chat);
}
const justIn = new WeakMap(); // cart button → when it put its product in

// ---------------------------------------------------------------- cart: one per chat, sorted by shop. +/- asks the app (onAction).
function cart(card) {
  const items = card.items.map(p => ({ ...p, qty: qtyOf(p), unitCents: Math.round(p.amount * 100), variant: p.size }));
  return `<div class="blk-card">${head(t('Warenkorb', 'Cart'), '', `<span class="blk-sub">${piecesText(items.reduce((n, p) => n + p.qty, 0))}</span>`)}
    <ul class="cart-shops">${shopsOf(items).map(shop => shop.html).join('')}</ul>
    <div class="blk-total"><div><span class="blk-label">${t('Summe, ohne Versand', 'Total, without shipping')}</span><b class="blk-money">${sumOf(items)}</b></div><button type="button" class="btn primary" data-say="${orderText()}">${t('Zur Kasse', 'Check out')}</button></div></div>`;
}
function cartAct({ card, d, host, onAction }) {
  if (!d?.q) return;
  const [i, by] = d.q.split(':').map(Number), item = card.items[i], chat = chatOf(host);
  // The card is drawn anew only once the server answered: a quick second tap counts on from the first one (setQty), not from the card.
  const line = item?.id != null && cartOf(chat)?.items.find(one => String(one.id) === String(item.id));
  if (line) setQty(chat, line, line.qty + by, async action => onAction?.(action));
  else if (item) onAction?.({ type: 'cartQty', item: item.id ?? i, qty: Math.max(0, qtyOf(item) + by) }); // 0 removes the item (the app deletes it)
}

// ---------------------------------------------------------------- data table
function grid(card) {
  return `<div class="blk-card blk-card--table"><div class="blk-table" tabindex="0" role="region" aria-label="${t('Tabelle', 'Table')} · ${esc(card.columns.join(', '))}"><table><thead><tr>${card.columns.map(c => `<th scope="col">${esc(c)}</th>`).join('')}</tr></thead><tbody>${card.rows.map(r => `<tr>${r.map(v => `<td>${esc(v)}</td>`).join('')}</tr>`).join('')}</tbody></table></div></div>`;
}
const fading = new WeakSet();
/** A table with hidden columns fades out on that side (blocks.css), like the row of products. */
function drawTables(root) {
  for (const table of root.querySelectorAll('.blk-table')) {
    if (fading.has(table)) continue;
    fading.add(table);
    const edges = () => {
      table.classList.toggle('has-before', table.scrollLeft >= 8);
      table.classList.toggle('has-after', table.scrollWidth - table.clientWidth - table.scrollLeft >= 8);
    };
    table.addEventListener('scroll', edges, { passive: true });
    new ResizeObserver(edges).observe(table);
  }
}

// ---------------------------------------------------------------- an order and its parcel: shop, status, a bar from carrier to door
const percent = value => { const raw = Number(value ?? 0); return Number.isFinite(raw) ? Math.round(Math.min(1, Math.max(0, raw)) * 100) : 0; };
/** The way of a parcel: the carrier's round mark rides on the bar towards the house at its end. */
const parcelBar = (card, pct) => `<div class="blk-progress${card.problem ? ' is-bad' : ''}${pct >= 100 ? ' is-done' : ''}" data-w="${pct}" role="progressbar"${card.progress != null ? ` aria-valuenow="${pct}"` : ''} aria-valuemin="0" aria-valuemax="100" aria-label="${t('Sendung', 'Shipment')}"><span class="blk-progress__way"><i class="blk-progress__fill"></i>${card.carrier ? logoHtml({ name: card.carrier, url: card.url, kinds: ['post'] }, { cls: 'blk-progress__carrier', letter: String(card.carrier).slice(0, 3), color: card.carrierColor || '#ffcc00', label: true }) : `<i class="blk-progress__carrier is-box">${svg('archive', 13)}</i>`}</span><i class="blk-progress__home">${svg(pct >= 100 ? 'check' : 'house', 16)}</i></div>`;
/** Shop or carrier, what happens now, what it is. */
const parcelHead = (logo, status, lines, bad) => `<div class="blk-who blk-who--ship">${logo}<div><b class="blk-order__status${bad ? ' is-bad' : ''}">${esc(status)}</b>${lines.filter(Boolean).map(line => `<span class="blk-sub">${esc(line)}</span>`).join('')}</div></div>`;
// The server's state names (shop/order.rs status_text) in both languages; an older card without `state` keeps its stored text.
const ORDER_STATE = {
  awaiting_approval: ['Wartet aufs Bezahlen', 'Waiting for payment'], approved: ['Wartet aufs Bezahlen', 'Waiting for payment'],
  paying: ['Bezahlen am Bildschirm', 'Pay on the screen'], waiting_3ds: ['Bezahlen am Bildschirm', 'Pay on the screen'],
  container_paying: ['Wird bezahlt', 'Paying'], paid: ['Bestellt, wird verpackt', 'Ordered, being packed'],
  shipped: ['Unterwegs', 'On its way'], out_for_delivery: ['Unterwegs', 'On its way'], delivered: ['Zugestellt', 'Delivered'],
  declined: ['Nicht bezahlt', 'Not paid'], failed: ['Problem', 'Problem'], problem: ['Problem', 'Problem'],
  price_changed: ['Preis geändert, neue Karte', 'Price changed, new card'], unknown: ['Unklar', 'Unclear'], confirming: ['Wird bestätigt', 'Being confirmed'],
  cancelled: ['Nicht bestellt', 'Not ordered'], expired: ['Nicht bestellt', 'Not ordered'],
};
export const orderStatus = card => (['paying', 'waiting_3ds'].includes(card.state) && paysSelf() ? t('Du bezahlst im Browser', 'You pay in your browser')
  : Object.hasOwn(ORDER_STATE, card.state || '') ? t(...ORDER_STATE[card.state]) : card.status);
const BAD = ['declined', 'failed', 'problem', 'cancelled', 'expired'];
/** An unclear order: the user can say that it was paid. It pays nothing. */
const unclear = card => `<p class="blk-sub">${paysSelf() ? t(`Bestellung nicht bestätigt, bitte im Shop nachsehen. Der Knopf bezahlt nichts, er hält nur fest, dass du ${esc(card.total)} bezahlt hast.`, `Order not confirmed, please check the shop. The button pays nothing, it only records that you have paid ${esc(card.total)}.`) : t(`Es ist unklar, ob bezahlt wurde (freigegeben: ${esc(card.total)}). Der Knopf bezahlt nichts, er hält nur fest, dass du schon bezahlt hast.`, `It is unclear whether this was paid (approved: ${esc(card.total)}). The button pays nothing, it only records that you have already paid.`)}</p>
  <div class="blk-foot"><button type="button" class="btn" data-paid="${esc(card.orderId)}">${t('Ja, wurde bezahlt', 'Yes, it was paid')}</button></div>`;
function order(card) {
  const logo = logoHtml({ name: card.shop, domain: card.domain, kinds: SHOP_KINDS }, { cls: 'blk-logo', letter: String(card.shop).slice(0, 1), color: card.color });
  const track = card.carrier ? `<button type="button" class="btn" data-say="${t('Verfolg das Paket bei', 'Track the parcel with')} ${esc(card.carrier)} · ${esc(card.shop)} ${esc(card.no || '')}">${esc(t(`Bei ${card.carrier} verfolgen`, `Track with ${card.carrier}`))}</button>` : '';
  return `<div class="blk-card">${parcelHead(logo, orderStatus(card), [[card.items, card.shop].filter(Boolean).join(' · ')], BAD.includes(card.state))}
    ${card.progress != null || card.carrier ? parcelBar(card, percent(card.progress)) : ''}
    ${card.state === 'unknown' && card.orderId ? unclear(card) : ''}
    ${card.no || track ? `<div class="blk-foot"><span class="blk-sub">${card.no ? `${t('Bestellung', 'Order')} ${esc(card.no)}` : ''}</span>${track}</div>` : ''}</div>`;
}

// ---------------------------------------------------------------- a parcel from any source (mail, carrier page): carrier, number, status, bar
function parcel(card) {
  const link = safeUrl(card.url), label = t(`Bei ${card.carrier} verfolgen`, `Track with ${card.carrier}`);
  const track = link
    ? `<a class="btn" href="${esc(link)}" target="_blank" rel="noopener noreferrer">${esc(label)} ${svg('external', 12)}</a>`
    : `<button type="button" class="btn" data-say="${esc(t(`Verfolg das Paket ${card.number} bei ${card.carrier}`, `Track parcel ${card.number} with ${card.carrier}`))}">${esc(label)}</button>`;
  const logo = card.shop ? logoHtml({ name: card.shop, kinds: SHOP_KINDS }, { cls: 'blk-logo', letter: String(card.shop).slice(0, 1) }) : `<span class="blk-who__icon">${svg('archive', 18)}</span>`;
  return `<div class="blk-card">${parcelHead(logo, card.status, [card.eta, [card.items, card.shop ? t(`Paket von ${card.shop}`, `Parcel from ${card.shop}`) : card.items || card.eta ? '' : t('Paket', 'Parcel')].filter(Boolean).join(' · ')])}
    ${parcelBar(card, percent(card.progress))}<div class="blk-foot"><span class="blk-sub blk-ship__no">${esc(card.carrier)} · ${esc(card.number)}</span>${track}</div></div>`;
}

export const DRAW = { products, cart, grid, order, parcel };
// One request per order: the button rests until the answer is there, and comes back when it did not work.
const orderAct = async ({ d, button, onAction }) => {
  if (!d.paid) return;
  button.disabled = true;
  if (!await onAction?.({ type: 'orderPaid', order: d.paid })) button.disabled = false;
};
export const ACT = { products: productsAct, cart: cartAct, order: orderAct };
