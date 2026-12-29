// The cart to look at, for a laptop: a round pill over the input bar says
// how much is in it; a tap lets the cart rise from below into the place of the chat (or over the page of a product), with one
// card per shop and "Zur Kasse" at the foot; a product that goes in flies to the pill as a small picture.
// What is in the cart is in cart.js. Nothing in here writes a message. Only "Zur Kasse" does.
import { confirmDialog, curve, ms, reducedMotion } from './ui.js';
import { t } from './i18n.js';
import { store } from './app.js';
import { svg } from './icons.js';
import { openContextMenu } from './context-menu.js';
import { hydrate, openDialog, sendNow } from './blocks.js';
import { cartOf, emptyCart, onCart, orderText, paintSteps, piecesText, roll, setQty, shopsOf, stepOf } from './cart.js';
import { dressPhotos } from './product-photo.js';

const RISE = 440, SINK = 300, FLY = 640;
const motion = (duration, more) => ({ duration: ms(duration), easing: curve('orbit-ease-out'), ...more });
/** A sheet only while it is on its way: at rest the page fills its place like the chat. */
const SHEET = { borderRadius: '22px 22px 0 0', boxShadow: '0 -10px 40px rgb(0 0 0 / .22)' };
const words = () => ({ empty: t('Dein Warenkorb ist leer', 'Your cart is empty') });

/** A page in the place of the chat: whoever goes somewhere else in the sidebar leaves it. Answers what ends that. */
export function followApp(ctl) {
  ctl.card.querySelector('.dialog-header').setAttribute('data-tauri-drag-region', '');
  const away = () => ctl.close(), chats = event => { if (event.target.closest?.('#sbList, #sbPins')) away(); };
  document.addEventListener('click', chats); window.addEventListener('orbit:open-settings', away);
  const stop = store.subscribe((state, previous) => { if (state.current?.id !== previous.current?.id || state.currentType !== previous.currentType) away(); });
  return () => { stop(); document.removeEventListener('click', chats); window.removeEventListener('orbit:open-settings', away); };
}

// ---------------------------------------------------------------- the page
/**
 * The cart of `chat`. `act` asks the app for a change (blocks.js wire), `ordered()` runs when "Zur Kasse" was pressed, `back()` is
 * where the focus goes when what opened the cart is gone with its last item. It follows every change, also those of the Orbi,
 * and stays open when it is empty.
 */
export function openCart({ host, chat, act, ordered, back }) {
  document.querySelectorAll('.prod-air').forEach(air => air.remove()); // a picture on its way does not fly over the cart
  let restless = 0, done = false, said = 0;
  const ctl = openDialog({
    title: t('Warenkorb', 'Cart'), className: 'free blk-dialog cart-page', layerClass: 'mw-layer pw-layer cart-layer', start: '.cart-body',
    body: `<div class="cart-body" tabindex="-1"><ul class="cart-shops"></ul></div><p class="cart-empty" aria-hidden="true">${words().empty}</p>
      <div class="cart-foot"><div class="cart-bar"><div class="cart-bar__text"><b>${svg('basket', 16)}<span data-pieces></span></b><span class="cart-bar__sum"><span data-total></span> · ${t('ohne Versand', 'without shipping')}</span></div><button type="button" class="btn primary" data-act="order">${t('Zur Kasse', 'Check out')}</button></div></div>
      <p class="sr-only" role="status"></p>`,
    leave: () => leave(), onClose: () => { stops.forEach(stop => stop()); const on = document.activeElement; if (!on || on === document.body || on.closest('.cart-layer')) back?.()?.focus({ preventScroll: true }); },
  }, {
    order: own => {
      if (done || performance.now() < restless || !cartOf(chat)?.items.length) return;
      done = true;
      own.close(); ordered?.(); sendNow(orderText(), chat);
    },
  }, host);
  const { card: frame } = ctl, find = selector => frame.querySelector(selector), list = find('.cart-shops'), foot = find('.cart-foot'), x = find('[data-close]');
  const more = document.createElement('button');
  Object.assign(more, { type: 'button', className: 'cart-more', innerHTML: svg('dots', 16), title: t('Mehr', 'More') });
  more.setAttribute('aria-label', t('Menü für den Warenkorb', 'Menu for the cart')); more.setAttribute('aria-haspopup', 'menu');
  x.after(more);
  const stops = [followApp(ctl), onCart(changed => { if (changed === chat) paint(true); }), () => clearTimeout(said)];

  /** Takes a row or a whole shop out: it fades, then its gap closes and what is below glides up. The last one leaves no gap to close. */
  function takeOut(el, last) {
    // What comes to lie under the pointer now takes no tap for a moment: the second one of a double click must neither order nor take out the next item.
    restless = performance.now() + 600;
    const near = [...list.querySelectorAll('.cart-row')].filter(row => !row.closest('.is-gone')), at = near.findIndex(row => el.contains(row)), next = near.slice(at).find(row => !el.contains(row)) || near[at - 1];
    if (el.contains(document.activeElement)) (last ? x : next?.querySelector('.blk-qty__b') || x).focus({ preventScroll: true });
    el.classList.add('is-gone'); el.inert = true;
    if (reducedMotion()) return el.remove();
    const height = `${el.offsetHeight}px`, { paddingTop, paddingBottom } = getComputedStyle(el), full = { height, paddingTop, paddingBottom, marginTop: '0px' };
    const gap = `${-(parseFloat(getComputedStyle(el.parentElement).rowGap) || 0)}px`;
    const way = last ? el.animate({ opacity: [1, 0] }, motion(260, { fill: 'forwards' })) : el.animate([
      { ...full, opacity: 1, easing: curve('orbit-ease-out') }, { ...full, opacity: 0, offset: .4, easing: curve('orbit-ease') },
      { height: '0px', paddingTop: '0px', paddingBottom: '0px', marginTop: gap, opacity: 0 }], { duration: ms(400), fill: 'forwards' });
    way.finished.catch(() => {}).then(() => el.remove());
  }
  const fresh = html => { const holder = document.createElement('ul'); holder.innerHTML = html; return holder.firstElementChild; };
  /** Brings `box` to what `entries` ([{ key, html, … }]) says; `stay(el, entry)` updates what is there already. */
  function match(box, attribute, entries, moves, last, stay) {
    const there = [...box.children].filter(el => !el.classList.contains('is-gone')), keys = new Set(entries.map(entry => entry.key));
    for (const el of there) if (!keys.has(el.dataset[attribute])) takeOut(el, last);
    for (const entry of entries) {
      const old = there.find(el => el.dataset[attribute] === entry.key);
      if (old) { stay(old, entry); continue; }
      const el = fresh(entry.html);
      box.append(el);
      if (moves && !reducedMotion()) el.animate({ opacity: [0, 1], translate: ['0 8px', '0 0'] }, motion(260));
    }
  }
  function paint(moves = false) {
    const { items = [], pieces = 0, total = '' } = cartOf(chat) || {}, empty = !items.length;
    match(list, 'shop', shopsOf(items).map(shop => ({ key: shop.shop, ...shop })), moves, empty, (el, shop) => {
      Object.assign(el.querySelector('.cart-shop__head b'), { textContent: shop.name, title: shop.name });
      roll(el.querySelector('.cart-shop__sum'), shop.sum);
      match(el.querySelector('ul'), 'row', shop.rows, moves, false, (row, { p, html }) => {
        paintSteps(row.querySelector('.cart-steps'), p.name, p.qty);
        const cost = row.querySelector('.cart-row__cost'), now = fresh(html).querySelector('.cart-row__cost').innerHTML;
        if (cost.innerHTML !== now) cost.innerHTML = now;
      });
    });
    hydrate(list); dressPhotos(list);
    if (empty && foot.contains(document.activeElement)) x.focus({ preventScroll: true });
    frame.classList.toggle('is-empty', empty); foot.inert = empty; more.hidden = empty;
    find('.cart-empty').setAttribute('aria-hidden', String(!empty));
    if (!empty) { roll(find('[data-pieces]'), piecesText(pieces)); roll(find('[data-total]'), total); }
    if (!moves) return;
    clearTimeout(said); // once for several quick steps
    said = setTimeout(() => { find('[role="status"]').textContent = empty ? words().empty : `${piecesText(pieces)}, ${total}`; }, 700);
  }
  list.addEventListener('click', event => {
    const button = event.target.closest('[data-q]'), key = button?.closest('.cart-row').dataset.row;
    const item = key != null && shopsOf(cartOf(chat)?.items || []).flatMap(shop => shop.rows).find(row => row.key === key)?.p, by = item && stepOf(button);
    if (by && performance.now() >= restless) setQty(chat, item, item.qty + by, act);
  });
  more.addEventListener('click', event => openContextMenu(more, {
    label: t('Menü für den Warenkorb', 'Menu for the cart'), placement: 'bottom end', focus: event.detail === 0 ? 'first' : undefined,
    items: [{ id: 'clear', icon: 'trash', danger: true, label: t('Warenkorb leeren', 'Empty the cart') }],
    onAction: async () => {
      const yes = await confirmDialog({ title: t('Warenkorb leeren?', 'Empty the cart?'), text: t('Alle Artikel werden herausgenommen.', 'All items are taken out.'), confirm: t('Leeren', 'Empty'), danger: true });
      if (yes && cartOf(chat)?.items.length) emptyCart(chat, act);
    },
  }));

  function leave() {
    // The second click of a double click on "×" or "Zur Kasse" must not reach the chat below (its send button lies right there).
    const shield = document.createElement('div');
    shield.className = 'cart-shield'; document.body.append(shield);
    setTimeout(() => shield.remove(), 350);
    if (reducedMotion()) return null;
    const from = frame.getBoundingClientRect().top; // also from the middle of its way up
    frame.getAnimations().forEach(way => way.cancel());
    return frame.animate([{ translate: `0 ${from}px`, ...SHEET }, { translate: `0 ${innerHeight}px`, ...SHEET }], motion(SINK, { easing: 'cubic-bezier(.4, 0, .6, 1)', fill: 'forwards' })).finished;
  }
  paint();
  if (!reducedMotion()) {
    frame.animate([{ translate: `0 ${innerHeight}px`, ...SHEET }, { translate: '0 0', ...SHEET }], motion(RISE));
    foot.firstElementChild.animate({ translate: ['0 64px', '0 0'] }, motion(RISE + 80));
  }
  return ctl;
}

// ---------------------------------------------------------------- the pill
const pills = new Set();
/** The pill of the cart in `host`. `chat()` names the chat it stands for, `open(pill)` opens the cart, `turned(moves)` hears when it comes or goes. */
export function createCartPill({ host, chat, open, turned }) {
  const el = document.createElement('button');
  el.type = 'button'; el.className = 'cart-pill'; el.dataset.open = 'false';
  el.innerHTML = `${svg('basket', 18)}<span></span>`;
  host.prepend(el);
  let key = null;
  /** `moves`: it changed while one looks at it. Another chat just shows its own. */
  const sync = (moves = false) => {
    const cart = cartOf(chat()), on = !!cart?.items.length, still = key !== chat() || !moves, was = el.dataset.open === 'true', count = el.lastElementChild;
    key = chat();
    if (on) { // the last number stays readable while the pill goes
      if (still || !was) count.textContent = cart.pieces; else roll(count, String(cart.pieces));
      el.title = t('Warenkorb öffnen', 'Open the cart'); el.setAttribute('aria-label', `${el.title} · ${piecesText(cart.pieces)} · ${cart.total}`);
    }
    if (on === was) return;
    el.classList.toggle('is-still', still); el.dataset.open = String(on);
    if (still) { void el.offsetWidth; el.classList.remove('is-still'); }
    turned?.(!still);
  };
  const pill = {
    el, chat, sync, get shown() { return el.isConnected && el.dataset.open === 'true'; },
    /** Something landed in it. */
    pop() { if (pill.shown && !reducedMotion()) el.animate([{ scale: 1 }, { scale: 1.16, filter: 'brightness(1.35)', offset: .4 }, { scale: 1 }], { duration: ms(380), easing: curve('orbit-ease') }); },
    remove() { stop(); pills.delete(pill); el.remove(); },
  };
  const stop = onCart(changed => { if (changed === chat()) sync(true); });
  el.addEventListener('click', () => {
    if (!reducedMotion()) el.animate([{ scale: 1.12, filter: 'brightness(1.5)' }, { scale: 1 }], { duration: ms(320), easing: curve('orbit-ease-out') });
    open(pill);
  });
  pills.add(pill); sync();
  return pill;
}

// ---------------------------------------------------------------- the flight into the pill
/**
 * A small picture of what went in (`picture`, HTML) flies from the middle of `start` in an arc to the pill of `chat` and turns once on
 * the way, as something thrown does: sideways at one speed, up and down as it falls. The pill that lies on top is the one that is seen.
 */
export function flyToCart(picture, start, chat) {
  const pill = [...pills].reverse().find(one => one.shown && one.chat() === chat);
  if (!pill || reducedMotion()) return;
  const middle = box => ({ x: box.left + box.width / 2, y: box.top + box.height / 2 }), from = middle(start.getBoundingClientRect()), to = middle(pill.el.getBoundingClientRect());
  if (!to.x && !to.y) return;
  const air = document.createElement('div');
  air.className = 'prod-air'; air.setAttribute('aria-hidden', 'true');
  // The first one is the picture, the others are its trail.
  air.innerHTML = '<div class="cart-fly"></div>'.repeat(5);
  for (const tile of air.children) tile.innerHTML = picture;
  document.body.append(air); dressPhotos(air);
  const far = Math.hypot(to.x - from.x, to.y - from.y), top = Math.max(56, Math.min(from.y, to.y) - Math.min(210, 90 + far * .16)), bend = 2 * top - (from.y + to.y) / 2;
  const steps = 28, path = Array.from({ length: steps + 1 }, (_, n) => {
    const u = n / steps, x = from.x + (to.x - from.x) * u, y = (1 - u) ** 2 * from.y + 2 * u * (1 - u) * bend + u ** 2 * to.y;
    const size = u < .2 ? .7 + 1.5 * u : 1 - .68 * ((u - .2) / .8) ** 1.4;
    return { transform: `translate(${x}px, ${y}px) translate(-50%, -50%) rotate(${-24 + 330 * u}deg) scale(${size})`, opacity: Math.min(1, u / .12, (1 - u) / .06) };
  });
  const duration = ms(Math.min(780, FLY + far * .12));
  const ways = [...air.children].map((tile, n) => { tile.style.setProperty('--trail', String([1, .4, .28, .17, .08][n])); return tile.animate(path, { duration, delay: ms(9 * n), fill: 'both' }); });
  ways[0].finished.then(() => { if (air.isConnected) pill.pop(); }, () => {});
  ways.at(-1).finished.catch(() => {}).then(() => air.remove());
}
