// What can be chosen on a product (color, size, storage …): the choices of its page (core/product-window.js) and what a
// choice means. The data is what product_variants.rs read in the shop: `options` [{name, values}], `variants`
// [{pick, price?, was?, stock?, image?, url?}], `shown` (the choice the card's price stands for), `chosen` (the
// preselection), `exact` (every combination is listed). A pick holds one index per option, -1 is none. What is not
// known is said, never filled with another variant's data.
import { esc } from './ui.js';
import { t } from './i18n.js';
import { imageSrc } from './blocks.js';
import { fare } from './blocks-flights.js';

export const hasOptions = p => Array.isArray(p?.options) && p.options.length > 0;

const KINDS = [
  ['color', ['color', 'colour', 'farbe', 'farbname', 'color name', 'farbton'], 'Farbe', 'Color', 'Farben', 'colors'],
  ['size', ['size', 'größe', 'groesse', 'größen', 'kleidergröße', 'schuhgröße'], 'Größe', 'Size', 'Größen', 'sizes'],
  ['storage', ['storage', 'speicher', 'speicherkapazität', 'speicherplatz', 'capacity'], 'Speicher', 'Storage', 'Speichergrößen', 'storage sizes'],
  ['material', ['material'], 'Material', 'Material', 'Materialien', 'materials'],
  ['pattern', ['pattern', 'muster'], 'Muster', 'Pattern', 'Muster', 'patterns'],
];
/** The same reading as product_variants.rs kind_of, else the label of a choice differs from the server's: "Größe / Size" is a size. */
const kindOf = name => { const n = String(name).toLowerCase().split('/').at(-1).replace(/:+$/, '').trim(); return KINDS.find(k => k[1].includes(n)); };
/** How a trait is headed: the known ones in the app's language, else as the shop writes it. */
export const traitName = name => { const k = kindOf(name); return k ? t(k[2], k[3]) : name; };

/** The preselection, one index per option. */
export const pickOf = p => (p.options || []).map((o, i) => { const at = p.chosen?.[i]; return at >= 0 && at < o.values.length ? at : -1; });

/** The words of a choice as the cart knows it (product_variants.rs label_of): "Schwarz · M"; a bare number carries its name. */
export const labelOf = (p, pick) => p.options.map((o, i) => {
  const value = o.values[pick[i]];
  return value === undefined ? '' : /^[\d.,/-]+$/.test(value) ? `${kindOf(o.name)?.[2] || o.name} ${value}` : value;
}).filter(Boolean).join(' · ');

/** The size or color the Orbi was asked for and the page offers no choice for: all of it on an entry without choices, else what
 *  is left beside them (`wish`, product_variants.rs). It goes into the cart and into the purchase; '' without one. */
export const wishOf = p => String((hasOptions(p) ? p.wish : p?.variant) ?? '').trim();

const fits = (variant, pick) => pick.every((i, axis) => i < 0 || variant.pick[axis] === i);
const soldOut = v => v?.stock === 'Nicht auf Lager';
/** Nothing of this product can be bought now. A price comparison (`offers`) says nothing about the stock of its shops. */
export const goneOf = p => (hasOptions(p) ? !!p.exact && !!p.variants?.length && p.variants.every(soldOut) : !p?.offers?.length && soldOut(p));

/**
 * What a choice stands for. `price` is null when it is not known; `from` is the lowest price still possible while
 * options are open and their prices differ.
 */
export function viewOf(p, pick) {
  const list = p.variants || [], complete = pick.every(i => i >= 0);
  const variant = complete ? list.find(v => fits(v, pick)) : undefined;
  // The page's own price stands for the variant it shows, named in full, never for another.
  const shown = complete && pick.every((i, axis) => p.shown?.[axis] === i);
  const view = {
    pick, complete, variant, shown, label: [labelOf(p, pick), wishOf(p) && `Wunsch: ${wishOf(p)}`].filter(Boolean).join(' · '), from: null, was: null,
    price: variant?.price || (shown ? p.price : null),
    stock: variant?.stock || (shown ? p.stock : '') || '',
    out: false, image: variant?.image || '', url: variant?.url || p.url,
  };
  if (view.price) view.was = variant?.price ? variant.was || null : p.was || null;
  const open = list.filter(v => fits(v, pick));
  view.out = complete ? soldOut(variant) || (!variant && !!p.exact) : !!p.exact && open.length > 0 && open.every(soldOut);
  if (!complete) {
    // One price for all that is still possible is said; several give the lowest; none at all leaves the page's own.
    const prices = open.map(v => v.price).filter(Boolean), known = prices.length && prices.length === open.length;
    if (!prices.length) view.price = p.price;
    else if (known && new Set(prices).size === 1) view.price = prices[0];
    else if (known && p.exact && prices.every(price => fare(price))) view.from = prices.reduce((a, b) => (fare(b).cents < fare(a).cents ? b : a));
    // The picture of the chosen color shows as soon as it is the same for every variant left.
    const pictures = new Set(open.map(v => v.image || ''));
    if (pick.some(i => i >= 0) && pictures.size === 1) view.image = [...pictures][0];
  }
  return view;
}

/** 'none': the source lists no such combination; 'out': sold out; else ''. */
export function valueState(p, pick, axis, i) {
  const open = (p.variants || []).filter(v => fits(v, pick.map((at, a) => (a === axis ? i : at))));
  if (!open.length) return p.exact ? 'none' : '';
  // Without every combination listed, only one option can say what is sold out.
  return (p.exact || p.options.length === 1) && open.every(soldOut) ? 'out' : '';
}

/** Chooses value `i` of option `axis`. When that fits nothing else chosen, the others give way, one kept after the other. */
export function choose(p, pick, axis, i) {
  const next = pick.map((at, a) => (a === axis ? i : at));
  if (!p.exact || (p.variants || []).some(v => fits(v, next))) return next;
  const kept = pick.map((_, a) => (a === axis ? i : -1));
  pick.forEach((at, a) => {
    if (a === axis || at < 0) return;
    kept[a] = at;
    if (!p.variants.some(v => fits(v, kept))) kept[a] = -1;
  });
  return kept;
}

/** The product as tiles, rows and small pictures write it: the price of its preselection, never another variant's. */
export function faceOf(p) {
  if (!hasOptions(p)) return p;
  const view = viewOf(p, pickOf(p));
  const price = view.from ? t(`ab ${view.from}`, `from ${view.from}`) : view.price || (view.complete ? t('Preis unbekannt', 'Price unknown') : t('Preis je nach Auswahl', 'Price by choice'));
  return { ...p, price, was: view.was };
}

/** The price that says whether it can go into the cart: the one of the choice, while one is open any that has one. The entry itself may only say "ab 19,99 €". */
export function cartPrice(p, pick = pickOf(p)) {
  if (!hasOptions(p)) return p.price;
  const view = viewOf(p, pick), fixed = v => { const price = fare(v.price); return price && !price.extra; };
  return view.complete ? view.price || '' : (p.variants || []).find(fixed)?.price || p.price;
}

/** Every page this product can lie in the cart under. */
export const urlsOf = p => [...new Set([p.url, ...(p.variants || []).map(v => v.url)].filter(Boolean))];

/** "3 Farben": the one word on a tile of the card; '' without a choice. */
export function moreText(p) {
  if (!hasOptions(p)) return '';
  const o = p.options.find(o => kindOf(o.name)?.[0] === 'color') || p.options[0], k = kindOf(o.name), n = o.values.length;
  return t(`${n} ${k ? k[4] : 'Varianten'}`, `${n} ${k ? k[5] : 'options'}`);
}

/** "Weiß", "schwarz matt", "Space Grey": a dot only for a color named by one of these words. */
const COLORS = [
  ['#111111', 'schwarz black'], ['#f5f5f5', 'weiß weiss white'], ['#8a8d91', 'grau grey gray'], ['#c9ccd1', 'silber silver'],
  ['#d93838', 'rot red'], ['#2f6fd6', 'blau blue'], ['#1f2d5c', 'navy marine dunkelblau'], ['#2f9e57', 'grün green'],
  ['#f2c531', 'gelb yellow'], ['#ef8a2b', 'orange'], ['#8a55c9', 'lila violett purple'], ['#ec7fb0', 'pink rosa'],
  ['#8b5a3c', 'braun brown'], ['#d9c7a3', 'beige sand'], ['#c9a227', 'gold'],
];
const dotOf = value => { const word = value.toLowerCase(); return COLORS.find(c => c[1].split(' ').includes(word))?.[0]; };

const LETTERS = ['xxxs', 'xxs', 'xs', 's', 'm', 'l', 'xl', 'xxl', 'xxxl', '4xl', '5xl', '6xl'];
const SAME = { '2xs': 'xxs', '2xl': 'xxl', '3xl': 'xxxl' };
const letterAt = value => { const word = value.toLowerCase().trim(); return LETTERS.indexOf(SAME[word] || word); };
const UNITS = { mb: .001, gb: 1, tb: 1000, mm: .1, cm: 1, m: 100, g: 1, kg: 1000, ml: 1, l: 1000 };
/** A number with its unit, on one scale per kind of unit; null when the value is not one. */
const amountOf = value => {
  const found = /^(\d+(?:[.,]\d+)?)\s*([a-z"”]*)/i.exec(value.trim());
  return found ? Number(found[1].replace(',', '.')) * (UNITS[found[2].toLowerCase()] || 1) : null;
};
/** The order values are shown in, as indices: XS … XXL, numbers ascending, else as the shop has them. */
export function orderOf(values) {
  const at = values.map((_, i) => i);
  for (const rank of [letterAt, amountOf]) {
    const ranks = values.map(rank);
    if (ranks.every(r => r !== null && r >= 0)) return at.sort((a, b) => ranks[a] - ranks[b]);
  }
  return at;
}

/** More values than this stand behind "Alle N zeigen". */
const FEW = 12;
/** The picture of a value: the same for all its variants, and not the same for all values. */
function picturesBy(p, axis) {
  const found = p.options[axis].values.map((_, i) => {
    const own = new Set((p.variants || []).filter(v => v.pick[axis] === i).map(v => v.image || ''));
    return own.size === 1 ? [...own][0] : '';
  });
  return new Set(found.filter(Boolean)).size > 1 ? found : [];
}

/** The rows of choices: per option a heading and a radio group. `ask` marks the option that still needs a choice. */
export function pickerHtml(p, pick, ask = -1) {
  return p.options.map((o, axis) => {
    const order = orderOf(o.values), pictures = picturesBy(p, axis), color = kindOf(o.name)?.[0] === 'color';
    const at = pick[axis] >= 0 ? pick[axis] : order[0], head = traitName(o.name);
    const chip = (i, n) => {
      const value = o.values[i], on = pick[axis] === i, state = valueState(p, pick, axis, i);
      const src = pictures[i] && imageSrc(pictures[i]), dot = !src && color && dotOf(value);
      const said = { out: t('ausverkauft', 'sold out'), none: t('nicht in dieser Kombination', 'not in this combination'), '': '' }[state];
      return `<button type="button" role="radio" class="pw-chip${state ? ` is-${state}` : ''}" data-axis="${axis}" data-value="${i}" aria-checked="${on}" tabindex="${i === at ? 0 : -1}"${said ? ` aria-label="${esc(`${value}, ${said}`)}" title="${esc(said)}"` : ''}${n >= FEW && !on ? ' hidden' : ''}>${src ? `<img class="pw-chip__pic" src="${esc(src)}" alt="">` : dot ? `<i class="pw-chip__dot" data-c="${dot}" aria-hidden="true"></i>` : ''}<span>${esc(value)}</span></button>`;
    };
    const more = o.values.length > FEW ? `<button type="button" class="blk-more pw-more" data-more="values">${t(`Alle ${o.values.length} zeigen`, `Show all ${o.values.length}`)}</button>` : '';
    return `<section class="pw-option${ask === axis ? ' is-asked' : ''}" data-option="${axis}"><h4>${esc(head)}${ask === axis ? ` <span class="pw-option__ask" role="alert">${t('Bitte wählen', 'Please choose')}</span>` : ''}</h4><div class="pw-chips" role="radiogroup" aria-label="${esc(head)}" aria-required="true">${order.map(chip).join('')}</div>${more}</section>`;
  }).join('');
}
