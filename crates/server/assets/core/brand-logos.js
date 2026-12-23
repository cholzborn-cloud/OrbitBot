// Real brand logos for the chat cards (flights, parcels, shops, hotels, the pay card). Three steps, first hit wins:
//   1. a vendored Simple Icons mark (core/brand-marks.js), found by IATA code, name or web address;
//   2. the brand's own favicon, which the server fetches once and keeps (GET /api/logos/{domain}); never a
//      third-party favicon service, so no outside service learns what the user looks at. The server only fetches
//      the sites listed here (airlines, carriers, big shops); a domain or link an Orbi wrote into a card asks with ?cached=1,
//      as a link in the chat does (core/markdown.js): showing a card must never make the server call a site the
//      card's words named, or a unique subdomain would tell its owner that the card was read and where the server is;
//   3. the letter badge the cards always had (also when the favicon is missing: the picture removes itself).
// CSP: no style="" and no on*="". The mark is an inline SVG whose own <rect> is the tile, so it needs no
// custom property; the letter badge keeps data-c, which blocks.js hydrate() turns into --c.
import { esc } from './ui.js';
import { MARKS } from './brand-marks.js';

const HEX = /^#[0-9a-f]{6}$/i;

/** Lower case, accents removed, `&` read as "and", everything else but letters and digits a space. */
export const norm = text => String(text ?? '').toLowerCase().normalize('NFD').replace(/[̀-ͯ]/g, '')
  .replace(/ß/g, 'ss').replace(/&/g, ' and ').replace(/[^a-z0-9]+/g, ' ').trim();

// Every name and alias as a token list, longest first: "Deutsche Post DHL" names Deutsche Post, not DHL.
const NAMES = Object.entries(MARKS)
  .flatMap(([key, m]) => [m.name, ...(m.aliases || [])].map(name => ({ key, kind: m.kind, tokens: norm(name).split(' ') })))
  .sort((a, b) => b.tokens.length - a.tokens.length);
const IATA = new Map(Object.entries(MARKS).flatMap(([key, m]) => (m.iata || []).map(code => [code, key])));
const DOMAINS = new Map(Object.entries(MARKS).flatMap(([key, m]) => (m.domains || []).map(label => [label, key])));

/** Airlines without a Simple Icons mark: their own site, so the server can fetch their favicon. */
export const AIRLINE_SITES = {
  EW: 'eurowings.com', '4U': 'eurowings.com', DE: 'condor.com', LX: 'swiss.com', OS: 'austrian.com', SK: 'flysas.com',
  TP: 'flytap.com', VY: 'vueling.com', SN: 'brusselsairlines.com', HV: 'transavia.com', TO: 'transavia.com',
  V7: 'volotea.com', AZ: 'ita-airways.com', EI: 'aerlingus.com', AY: 'finnair.com', A3: 'aegeanair.com',
  CX: 'cathaypacific.com', LS: 'jet2.com', XQ: 'sunexpress.com', '2L': 'helvetic.com', EN: 'airdolomiti.it',
};
/** The same airlines by name, for cards that carry `TAP` or no code at all. */
const AIRLINE_NAMES = [['eurowings', 'EW'], ['condor', 'DE'], ['swiss', 'LX'], ['austrian', 'OS'], ['sas', 'SK'], ['scandinavian airlines', 'SK'],
  ['tap', 'TP'], ['tap air portugal', 'TP'], ['vueling', 'VY'], ['brussels airlines', 'SN'], ['transavia', 'HV'], ['volotea', 'V7'],
  ['ita airways', 'AZ'], ['aer lingus', 'EI'], ['finnair', 'AY'], ['aegean', 'A3'], ['cathay pacific', 'CX'], ['jet2', 'LS'], ['sunexpress', 'XQ']]
  .map(([name, code]) => [name.split(' '), code]);
/** Parcel carriers without a mark, by name. */
const CARRIER_SITES = { gls: 'gls-pakete.de', amazon: 'amazon.de', 'amazon logistics': 'amazon.de', 'post at': 'post.at', 'swiss post': 'post.ch', postnl: 'postnl.de' };

/** Big shops without a mark, by the first word of their name or address: their own site, listed here, so the server may ask it once. */
const SHOP_SITES = { amazon: 'amazon.de', idealo: 'idealo.de', mediamarkt: 'mediamarkt.de', saturn: 'saturn.de', expert: 'expert.de', cyberport: 'cyberport.de', alternate: 'alternate.de',
  notebooksbilliger: 'notebooksbilliger.de', conrad: 'conrad.de', thomann: 'thomann.de', coolblue: 'coolblue.de', alza: 'alza.de', galaxus: 'galaxus.de', computeruniverse: 'computeruniverse.net',
  euronics: 'euronics.de', kaufland: 'kaufland.de', lidl: 'lidl.de', tchibo: 'tchibo.de', dm: 'dm.de', rossmann: 'rossmann.de', douglas: 'douglas.de', obi: 'obi.de', hornbach: 'hornbach.de', bauhaus: 'bauhaus.info',
  decathlon: 'decathlon.de', aboutyou: 'aboutyou.de', thalia: 'thalia.de', geizhals: 'geizhals.de' };
/** A shop of that list by its name ("Amazon", "expert.de", "MediaMarkt"): the whole name, never a word inside another one. */
const shopSite = name => { const plain = norm(name).replace(/ (?:de|com|net|info)$/, '').replace(/ /g, ''); return Object.hasOwn(SHOP_SITES, plain) ? SHOP_SITES[plain] : ''; };

const has = (hay, needle) => {
  for (let i = 0; i + needle.length <= hay.length; i++) if (needle.every((t, j) => hay[i + j] === t)) return true;
  return false;
};
/** The mark whose name or alias appears as whole words in `text` ("DHL Paket" → dhl; "Groupshop" → none). */
export function byName(text, kinds) {
  const hay = norm(text).split(' ').filter(Boolean);
  if (!hay.length) return null;
  const hit = NAMES.find(n => (!kinds || kinds.includes(n.kind)) && has(hay, n.tokens));
  return hit ? hit.key : null;
}

/** The two-letter airline code of `LH`, `LH 400` or `lh400`, else ''. */
export const iataOf = code => /^([a-z0-9]{2})(?:[\s-]?\d{1,4}[a-z]?)?$/i.exec(String(code ?? '').trim())?.[1].toUpperCase() || '';
export const byIata = code => IATA.get(iataOf(code)) || null;

/** The host name of a link or a bare domain ("www.zalando.de" → "zalando.de"), else ''. */
export function hostOf(value) {
  const text = String(value ?? '').trim();
  if (!text) return '';
  let host = '';
  try { host = new URL(/^[a-z]+:\/\//i.test(text) ? text : `https://${text}`).hostname.toLowerCase(); } catch { return ''; }
  host = host.replace(/^www\./, '');
  return /^(?=.{4,253}$)([a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,63}$/.test(host) ? host : '';
}
/** The label a shop is known by: "shop.zalando.de" → "zalando", "amazon.co.uk" → "amazon". */
export function siteLabel(host) {
  const parts = hostOf(host).split('.');
  if (parts.length < 2) return '';
  const second = parts.at(-2);
  return parts.length > 2 && parts.at(-1).length === 2 && ['co', 'com', 'org', 'net', 'ac', 'gov'].includes(second) ? parts.at(-3) : second;
}
export const byDomain = host => DOMAINS.get(siteLabel(host)) || null;

/** The card scheme of a card number from its first digits (BIN), as a mark key, else null. */
export function cardBrand(number) {
  const d = String(number ?? '').replace(/\D/g, '');
  const n = len => Number(d.slice(0, len));
  if (!d) return null;
  if (d[0] === '4') return 'visa';
  if (d.length >= 2 && (n(2) === 34 || n(2) === 37)) return 'americanexpress';
  if (d.length >= 2 && n(2) >= 51 && n(2) <= 55) return 'mastercard';
  if (d.length >= 4 && n(4) >= 2221 && n(4) <= 2720) return 'mastercard';
  if (d.length >= 4 && (n(4) === 6011 || (n(3) >= 644 && n(3) <= 649) || n(2) === 65)) return 'discover';
  if (d.length >= 4 && n(4) >= 3528 && n(4) <= 3589) return 'jcb';
  if (d.length >= 3 && ((n(3) >= 300 && n(3) <= 305) || n(2) === 36 || n(2) === 38 || n(2) === 39)) return 'dinersclub';
  return null;
}

/**
 * What to draw for a brand: `{ mark, name }` (a vendored mark), `{ site, name }` (the brand's favicon through
 * our server) or null. `kinds` limits name matches (a shop called "United" is not United Airlines). A site taken
 * from the card's own `domain` or `url` carries `cached: true`: the server answers it only from what it keeps.
 */
export function brandOf({ code, name, domain, url, brand, kinds } = {}) {
  const found = (brand && MARKS[brand] ? brand : null) || byIata(code) || byName(name, kinds) || byDomain(domain) || byDomain(url);
  if (found) return { mark: found, name: MARKS[found].name };
  const words = norm(name).split(' ');
  const airline = !kinds || kinds.includes('air') ? AIRLINE_NAMES.find(([tokens]) => has(words, tokens))?.[1] : '';
  const own = (list, key) => (Object.hasOwn(list, key) ? list[key] : '');
  const known = own(AIRLINE_SITES, iataOf(code)) || own(AIRLINE_SITES, airline) || own(CARRIER_SITES, norm(name)) || (kinds?.includes('shop') ? shopSite(name) : '');
  if (known) return { site: known, name: String(name || known) };
  const site = hostOf(domain) || hostOf(url);
  return site ? { site, name: String(name || site), cached: true } : null;
}

/** The mark as an SVG whose own rounded box is the tile: white, or the brand colour where that is the norm. */
export const markSvg = key => {
  const m = MARKS[key];
  return m ? `<svg viewBox="-6 -6 36 36" aria-hidden="true" focusable="false"><rect x="-6" y="-6" width="36" height="36" fill="${m.tile || '#FFFFFF'}"/><path fill="${m.ink}" d="${m.d}"/></svg>` : '';
};

/**
 * A logo in the box `cls` (blk-logo, blk-logo blk-logo--sm, blk-fav, blk-progress__carrier, chat-tile …).
 * `letter` is the old badge text and the last fallback, `color` its #rrggbb background. With `label` the logo
 * names the brand for screen readers (use it where the name is not printed beside it).
 */
export function logoHtml(target, { cls = 'blk-logo', letter = '', color = '', label = false } = {}) {
  const found = target && (target.mark || target.site) ? target : brandOf(target || {});
  const name = found?.name || target?.name || '';
  const aria = label && name ? ` role="img" aria-label="${esc(name)}"` : ' aria-hidden="true"';
  if (found?.mark) return `<i class="${cls} brand-logo"${aria}>${markSvg(found.mark)}</i>`;
  const c = HEX.test(String(color)) ? ` data-c="${esc(color)}"` : '';
  const text = esc(String(letter || name).slice(0, 3));
  const src = found?.site ? logoSrc(found.site, found.cached) : '';
  if (src) return `<i class="${cls} brand-site"${c}${aria}><span>${text}</span><img src="${src}" alt=""${here.has(src) ? ' class="is-here"' : ''} data-logo loading="lazy" decoding="async"></i>`;
  return `<i class="${cls}"${c}${aria}>${text}</i>`;
}

// Favicon addresses the server answered 404 for, with the time of the miss. The chat rebuilds its HTML on every update, so without
// this every render made a new <img> that asked the server again and logged one more 404. A miss is trusted for 10 minutes; after
// that a card may have fetched the favicon meanwhile (logos.rs keeps it), so it is asked once more.
const MISS_MS = 10 * 60 * 1000;
const missing = new Map();
/** Logos that have arrived: a badge shows its letters until then, and a redraw shows the logo at once. */
const here = new Set();
/** The address of a site's favicon, or '' while the server said it has none: then the badge or globe underneath shows. */
export function logoSrc(site, cached = false) {
  const src = `/api/logos/${encodeURIComponent(site)}${cached ? '?cached=1' : ''}`;
  const at = missing.get(src);
  if (at === undefined) return src;
  if (Date.now() - at < MISS_MS) return '';
  missing.delete(src);
  return src;
}

// A favicon the server could not find answers 404: drop the picture so the letter badge underneath shows, and remember the miss.
if (typeof document !== 'undefined' && !globalThis.__brandLogoFallback) {
  globalThis.__brandLogoFallback = true;
  document.addEventListener('error', event => {
    const image = event.target;
    if (image instanceof HTMLImageElement && image.hasAttribute('data-logo')) {
      const src = image.getAttribute('src');
      if (src?.startsWith('/api/logos/')) missing.set(src, Date.now());
      image.closest('.brand-site')?.classList.remove('brand-site');
      image.remove();
    }
  }, true);
  document.addEventListener('load', event => {
    const image = event.target;
    if (image instanceof HTMLImageElement && image.hasAttribute('data-logo')) { here.add(image.getAttribute('src')); image.classList.add('is-here'); }
  }, true);
}
