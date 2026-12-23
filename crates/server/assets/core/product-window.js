// The page of a product: it takes the place of the chat, the sidebar stays. The picture at the left, what one wants to know
// before buying at the right, the other products of the card below. A tap on another product changes the page; nothing
// opens a second one. Motion, as with the hotels (core/map-window.js): the photo flies from its tile on the card into the
// page and back, and from a small one below to the large place. Text follows a moment later.
import { curve, esc, ms, reducedMotion } from './ui.js';
import { t } from './i18n.js';
import { svg } from './icons.js';
import { chatOf, fav, hydrate, openDialog, safeUrl, shopOf } from './blocks.js';
import { gallery, picturesOf, wireGallery } from './gallery.js';
import { flyProduct, inSight, photo, snapPhoto } from './product-photo.js';
import { logoHtml } from './brand-logos.js';
import { calmSteps, lineOf, onCart, paintSteps, sells, stepOf, stepsHtml } from './cart.js';
import { createCartPill, flyToCart, followApp } from './cart-window.js';

const OPEN = 440, TURN = 380, CLOSE = 320;
/** Offers and rows of the data sheet shown before "Alle zeigen". */
const FEW_OFFERS = 3, FEW_ROWS = 7;
const motion = (duration, more) => ({ duration: ms(duration), easing: curve('orbit-ease-out'), ...more });
const bare = url => { try { return new URL(url).hostname.replace(/^www\./, ''); } catch { return ''; } };
const number = n => Number(n).toLocaleString(t('de-DE', 'en-GB'));

/** The offer a product stands for: the one of its shop, else the first. */
export const offerOf = p => Math.max(0, (p.offers || []).findIndex(offer => offer.shop === p.shop));
/** Five stars, filled as far as the rating goes. */
const starRow = value => `<span class="pw-stars" data-w="${Math.max(0, Math.min(100, value * 20))}" role="img" aria-label="${t(`${number(value)} von 5 Sternen`, `${number(value)} of 5 stars`)}"><span>${svg('starfill', 13).repeat(5)}</span><span class="pw-stars__on">${svg('starfill', 13).repeat(5)}</span></span>`;
const good = text => /auf lager|lieferbar|in stock|sofort/i.test(text) && !/nicht|später|not |kein/i.test(text);

/** "bis Do. 24.12." alone could be anything: it is when it arrives. */
const arrives = text => (/^bis\b/i.test(text || '') ? t(`Lieferung ${text}`, `Delivery ${text}`) : text || '');
/** What an offer costs with shipping; the same sum is not said twice. */
const shipping = offer => (!offer?.total ? '' : offer.total === offer.price ? t('Versand gratis', 'Free shipping') : t(`${offer.total} mit Versand`, `${offer.total} with shipping`));

/** The price of the chosen offer. */
const costHtml = (p, offer, saving) => `<b class="blk-money">${esc((offer || p).price)}</b>${p.was && (!offer || offer.price === p.price) ? `<s>${esc(p.was)}</s>${saving}` : ''}`;
const fact = (name, value) => (value ? `<div><dt>${name}</dt><dd>${value}</dd></div>` : '');
/** Who sells it, what comes on top and when it is there; the seller leads to its page when that is the page of the product. */
function sellerHtml(p, offer) {
  const from = offer || p, url = safeUrl(offer?.url || (!offer || offer.shop === p.shop ? p.url : ''));
  const name = `${fav(from.shop, p.color, offer ? '' : p.url)}<span>${esc(from.shop)}</span>`;
  const sum = !offer?.total ? '' : offer.total === offer.price ? t('gratis', 'free') : esc(shipping(offer));
  return fact(t('Verkäufer', 'Seller'), url ? `<a class="pw-shop" href="${esc(url)}" target="_blank" rel="noopener noreferrer" title="${esc(t(`Auf ${bare(url)} ansehen`, `View on ${bare(url)}`))}">${name}${svg('arrowUpRight', 12)}</a>` : `<span class="pw-shop">${name}</span>`)
    + fact(t('Versand', 'Shipping'), sum) + fact(t('Lieferung', 'Delivery'), esc(String(offer?.delivery || (!offer && p.delivery) || '').replace(/^(lieferung|delivery)\s+/i, '')))
    + fact(t('Verfügbarkeit', 'Availability'), p.stock && `<span class="${good(p.stock) ? 'blk-open' : ''}">${esc(p.stock)}</span>`)
    + fact(t('Bewertung', 'Rating'), p.rating != null && `<span class="pw-rate">${starRow(p.rating)}<span>${number(p.rating)}</span>${p.reviews ? `<span class="blk-sub">(${number(p.reviews)})</span>` : ''}</span>`);
}
function offersHtml(p, chosen) {
  const list = p.offers || [];
  if (list.length < 2) return '';
  const row = (offer, i) => `<button type="button" class="pw-offer" role="radio" data-offer="${i}" aria-checked="${i === chosen}" tabindex="${i === chosen ? 0 : -1}"${i >= FEW_OFFERS && i !== chosen ? ' hidden' : ''}>${logoHtml(shopOf(offer.shop), { cls: 'blk-logo', letter: String(offer.shop).slice(0, 1) })}
      <span class="pw-offer__shop"><b>${esc(offer.shop)}</b>${offer.total || offer.delivery ? `<span class="blk-sub">${[shipping(offer), offer.total ? offer.delivery : arrives(offer.delivery)].filter(Boolean).map(esc).join(' · ')}</span>` : ''}</span>
      <b class="blk-money">${esc(offer.price)}</b><span class="pw-offer__radio" aria-hidden="true">${svg('check', 11)}</span></button>`;
  const more = list.length > FEW_OFFERS ? `<button type="button" class="blk-more pw-more" data-more="offers">${t(`Alle ${list.length} Shops zeigen`, `Show all ${list.length} shops`)} ${svg('chevd', 12)}</button>` : '';
  return `<section class="pw-part"><h4>${t('Angebote', 'Offers')}${p.offerCount > list.length ? ` <span class="blk-sub">${t(`${number(p.offerCount)} insgesamt`, `${number(p.offerCount)} in total`)}</span>` : ''}</h4><div class="pw-offers" role="radiogroup" aria-label="${t('Shop wählen', 'Choose a shop')}">${list.map(row).join('')}</div>${more}</section>`;
}
function detailsHtml(p) {
  const rows = Object.entries(p.details || {});
  if (!rows.length) return '';
  const more = rows.length > FEW_ROWS + 1 ? `<button type="button" class="blk-more pw-more" data-more="details">${t(`Alle ${rows.length} Daten zeigen`, `Show all ${rows.length} details`)} ${svg('chevd', 12)}</button>` : '';
  return `<section class="pw-part"><h4>Details</h4><dl class="blk-dl pw-dl">${rows.map(([name, value], i) => `<div${more && i >= FEW_ROWS ? ' hidden' : ''}><dt>${esc(name)}</dt><dd>${esc(value)}</dd></div>`).join('')}</dl>${more}</section>`;
}
const points = (p, key, icon, cls) => (p[key] || []).map(text => `<li class="${cls}">${svg(icon, 13)}<span>${esc(text)}</span></li>`).join('');
/** Above the buttons: what it is and what it costs. */
function topHtml(p, chosen, { saving, badge }) {
  const kind = [p.brand && !p.name.toLowerCase().startsWith(p.brand.toLowerCase()) ? p.brand : '', p.kind].filter(Boolean).map(esc).join(' · ');
  return `<header class="pw-head">${badge || kind ? `<span class="pw-kind">${[badge, kind].filter(Boolean).join(' · ')}</span>` : ''}<h3 class="pw-name">${esc(p.name)}</h3>${p.note ? `<p class="pw-note">${esc(p.note)}</p>` : ''}</header>
    <div class="pw-price" aria-live="polite">${costHtml(p, (p.offers || [])[chosen], saving)}</div>`;
}
/** Below the buttons: the seller, other offers, then all that is known. */
function restHtml(p, chosen) {
  const said = points(p, 'pros', 'check', 'is-good') + points(p, 'cons', 'minus', ''), chips = (p.features || []).map(text => `<li class="blk-chip">${esc(text)}</li>`).join('');
  return `<dl class="blk-dl pw-dl pw-seller">${sellerHtml(p, (p.offers || [])[chosen])}</dl>${offersHtml(p, chosen)}${detailsHtml(p)}
    ${said || chips ? `<section class="pw-part"><h4>${t('Gut zu wissen', 'Good to know')}</h4>${chips ? `<ul class="blk-chips">${chips}</ul>` : ''}${said ? `<ul class="blk-stay__terms pw-points">${said}</ul>` : ''}</section>` : ''}
    ${p.about ? `<section class="pw-part"><h4>${t('Beschreibung', 'Description')}</h4><p class="blk-about">${esc(p.about)}</p></section>` : ''}`;
}

/**
 * Opens the page on product `first`. `look(p, i)` gives what the card knows about it ({ saving, badge, mark }: HTML), `tile()`
 * the photo of the shown product on the card as it is now, `reveal(i)` brings the tile of product `i` into sight, `add(i, offer)` puts it into the cart, `change(item, qty)`
 * changes how many of it there are, `buy(p, offer)` writes to the Orbi, `cart(ordered, back)` opens the cart over this page (see openCart).
 */
export function openProducts({ card, first, host, chat = chatOf(host), look, tile, reveal, add, change, buy, cart }) {
  const items = card.items, main = i => picturesOf(items[i])[0];
  let at = first, chosen = offerOf(items[first]), land = () => {}; // land: ends the flight of a photo into the page, if there is one
  const mini = (p, i) => `<button type="button" class="pw-mini" data-show="${i}" aria-label="${esc(`${p.name} · ${p.price}`)}" title="${esc(p.name)}">${photo(main(i), 'pw-mini__pic', { fallback: look(p, i).mark })}<span class="pw-mini__name">${esc(p.name)}</span><span class="blk-money">${esc(p.price)}</span></button>`;
  const ctl = openDialog({
    title: items[first].name, label: items[first].name, className: 'free blk-dialog pw', layerClass: 'mw-layer pw-layer', start: sells(items[first]) ? '[data-act="cart"]' : '[data-act="buy"]',
    body: `<div class="pw-body"><div class="pw-page"><div class="pw-media"><div class="pw-stage"></div></div>
      <div class="pw-side" tabindex="-1"><div class="pw-text pw-top"></div>
        <div class="pw-acts"><div class="pw-put"><button type="button" class="btn" data-act="cart">${t('In den Warenkorb', 'Add to cart')}</button>${stepsHtml('', 1)}</div><button type="button" class="btn primary" data-act="buy">${t('Jetzt kaufen', 'Buy now')}</button></div>
        <div class="pw-text pw-rest"></div></div>
      ${items.length > 1 ? `<section class="pw-part pw-others"><h4>${t('Weitere Treffer', 'More results')}</h4><div class="pw-minis" role="group" aria-label="${t('Weitere Treffer', 'More results')}">${items.slice(0, 24).map(mini).join('')}</div></section>` : ''}</div></div>`,
    leave: layer => leave(layer), onClose: () => stops.forEach(stop => stop()),
  }, {
    buy: own => { const p = items[at]; own.close(); buy(p, (p.offers || [])[chosen]); },
    cart: () => {
      if (inside() || performance.now() < settled) return;
      add(at, items[at].offers?.length ? chosen : null);
      flyToCart(photo(main(at), 'cart-fly__pic', { fallback: look(items[at], at).mark, lazy: false }), find('.pw-put'), chat);
      if (pill.shown) find('.pw-acts').scrollIntoView({ block: 'nearest', behavior: reducedMotion() ? 'auto' : 'smooth' }); // the pill must not lie on the buttons
    },
  }, host);
  const { card: frame, layer } = ctl, find = selector => frame.querySelector(selector), parts = () => frame.querySelectorAll('.pw-text > *');
  // A page, not a window over one: an arrow leads back, and whoever goes somewhere else in the sidebar leaves it.
  const back = find('.dialog-header [data-close]');
  back.innerHTML = svg('chevl', 18); back.title = t('Zurück zum Chat', 'Back to the chat'); back.setAttribute('aria-label', back.title);
  /** The row of the cart with this product from the chosen shop. */
  const inside = () => lineOf(chat, items[at].url, items[at].offers?.length ? items[at].offers[chosen].shop : undefined);
  let gone = false, settled = 0; // gone: ordered in the cart above; settled: until when a tap may still be the second one of the tap that changed the button
  /** The photo that is seen in the window now. */
  const seen = () => { const strip = find('.blk-gal__strip'); return strip?.children[Math.round(strip.scrollLeft / strip.clientWidth) || 0] || null; };

  /** "In den Warenkorb" puts it in and turns into the steps for how many; at none it is that button again. */
  function button(moves = false) {
    const put = find('.pw-put'), add = put.firstElementChild, steps = put.lastElementChild, item = inside(), on = !!item;
    put.hidden = !sells(items[at], (items[at].offers || [])[chosen]?.price); // without its page or a fixed price it cannot lie in the cart
    steps.setAttribute('aria-label', `${t('Menge', 'Quantity')} · ${items[at].name}`);
    if (on) paintSteps(steps, items[at].name, item.qty);
    if (put.dataset.on === String(on)) return;
    const focused = put.contains(document.activeElement);
    put.dataset.on = String(on); add.inert = on; steps.inert = !on;
    if (focused) (on ? steps.lastElementChild : add).focus({ preventScroll: true });
    if (moves && on) calmSteps(steps); else if (moves) settled = performance.now() + 450;
  }
  find('.cart-steps').addEventListener('click', event => {
    const pressed = event.target.closest('[data-q]'), item = inside(), by = pressed && item ? stepOf(pressed) : 0;
    if (by) change(item, item.qty + by);
  });
  const pill = createCartPill({ host: frame, chat: () => chat, open: () => cart(() => { gone = true; ctl.close(); }, () => find('[data-act="cart"]')) });
  const stops = [onCart(changed => { if (changed === chat) button(true); }), followApp(ctl), () => pill.remove()];

  function put(i) {
    const p = items[i];
    at = i; chosen = offerOf(p);
    find('.pw-stage').innerHTML = gallery(p, photo) || photo(null, 'pw-blank', { fallback: look(p, i).mark });
    find('.pw-top').innerHTML = topHtml(p, chosen, look(p, i));
    find('.pw-rest').innerHTML = restHtml(p, chosen);
    frame.setAttribute('aria-label', p.name);
    for (const el of frame.querySelectorAll('[data-show]')) el.setAttribute('aria-current', String(Number(el.dataset.show) === i));
    if (picturesOf(p).length) wireGallery(find('.pw-stage'));
    hydrate(find('.pw-side')); hydrate(find('.pw-stage'));
    find('.pw-body').scrollTop = 0;
    button();
  }
  /** Brings a photo (`from`, see snapPhoto) into the page; what stood there (`was`) stays below it until then. */
  function arrive(from, options, was = null) {
    const strip = find('.blk-gal__strip'), to = !reducedMotion() && from && strip && snapPhoto(strip.firstElementChild);
    if (!to) return false;
    if (was) { was.classList.add('prod-was'); strip.before(was); }
    strip.classList.add('is-arriving');
    const way = flyProduct(layer, from, to, options);
    const own = () => { if (land !== own) return; land = () => {}; if (way.playState === 'running') way.finish(); strip.classList.remove('is-arriving'); was?.remove(); };
    land = own;
    way.finished.then(own, () => {});
    return true;
  }
  function show(i) {
    if (i === at) return;
    land(); // a quick second tap: the first photo is there
    const was = seen()?.cloneNode(true), el = find(`[data-show="${i}"]`), from = snapPhoto(el.querySelector('.prod-ph'));
    put(i);
    if (reducedMotion()) return;
    if (!arrive(inSight(from) && from, motion(TURN), was)) find('.pw-stage').animate({ opacity: [0, 1] }, motion(200));
    // Only what is in sight comes in, one part after the other.
    [...parts()].forEach((part, n) => part.animate({ opacity: [0, 1], translate: ['0 8px', '0 0'] }, motion(260, { delay: ms(40 + Math.min(n, 5) * 28), fill: 'backwards' })));
  }
  function leave() {
    if (gone) return null; // under the cart that goes down: nobody sees it leave
    land(); reveal(at);
    const box = tile(), target = box && snapPhoto(box), shown = seen(), from = shown && !shown.previousElementSibling ? snapPhoto(shown) : null; // only its first picture is the one of the card
    if (reducedMotion()) return null;
    const options = motion(CLOSE, { fill: 'forwards' }), shade = getComputedStyle(layer).backgroundColor;
    const ways = [layer.animate({ backgroundColor: [shade, 'transparent'] }, options), frame.animate({ opacity: [1, 0], translate: ['0 0', '0 10px'] }, motion(220, { fill: 'forwards' }))];
    if (inSight(from) && inSight(target)) {
      box.classList.add('is-waiting');
      find('.blk-gal__strip').classList.add('is-arriving');
      ways.push(flyProduct(layer, from, target, motion(CLOSE)));
      ways[2].finished.catch(() => {}).then(() => { box.classList.remove('is-waiting'); tile()?.classList.remove('is-waiting'); });
    }
    return Promise.all(ways.map(way => way.finished));
  }

  put(first);
  const from = snapPhoto(tile());
  if (!reducedMotion()) {
    layer.animate({ backgroundColor: ['transparent', getComputedStyle(layer).backgroundColor] }, motion(260));
    arrive(inSight(from) && from, motion(OPEN));
    frame.animate({ opacity: [0, 1], translate: ['0 10px', '0 0'] }, motion(320));
    [...parts()].forEach((part, n) => part.animate({ opacity: [0, 1], translate: ['0 10px', '0 0'] }, motion(320, { delay: ms(90 + Math.min(n, 6) * 32), fill: 'backwards' })));
  }

  /** Another shop: its price and delivery take the place of the ones before. */
  function choose(i, focus) {
    if (i === chosen) return;
    chosen = i;
    const p = items[at];
    for (const el of frame.querySelectorAll('[data-offer]')) { const on = Number(el.dataset.offer) === i; el.setAttribute('aria-checked', String(on)); el.tabIndex = on ? 0 : -1; if (on && focus) el.focus(); }
    const box = find('.pw-price'), seller = find('.pw-seller');
    box.innerHTML = costHtml(p, p.offers[i], look(p, at).saving);
    seller.innerHTML = sellerHtml(p, p.offers[i]);
    hydrate(seller);
    if (!reducedMotion()) for (const part of [...box.children, ...seller.querySelectorAll('dd')]) part.animate({ opacity: [0, 1], translate: ['0 6px', '0 0'] }, motion(220));
    button();
  }
  frame.addEventListener('click', event => {
    const el = event.target.closest('[data-show], [data-offer], [data-more]');
    if (!el) return;
    if (el.dataset.show != null) return show(Number(el.dataset.show));
    if (el.dataset.offer != null) return choose(Number(el.dataset.offer));
    // The hidden rows come in below the ones that are there; the button goes.
    const list = el.previousElementSibling, hidden = [...list.querySelectorAll('[hidden]')];
    hidden.forEach((row, n) => { row.hidden = false; if (!reducedMotion()) row.animate({ opacity: [0, 1], translate: ['0 -6px', '0 0'] }, motion(220, { delay: ms(Math.min(n, 8) * 18), fill: 'backwards' })); });
    el.remove();
    (hidden[0]?.matches('button') ? hidden[0] : find('.pw-side')).focus?.({ preventScroll: true });
  });
  frame.addEventListener('keydown', event => {
    const step = { ArrowUp: -1, ArrowLeft: -1, ArrowDown: 1, ArrowRight: 1 }[event.key], list = event.target.closest?.('.pw-offers');
    if (!step || !list) return;
    event.preventDefault();
    const open = [...list.querySelectorAll('[data-offer]:not([hidden])')], next = open[(open.indexOf(event.target.closest('[data-offer]')) + step + open.length) % open.length];
    choose(Number(next.dataset.offer), true);
  });
  return ctl;
}
