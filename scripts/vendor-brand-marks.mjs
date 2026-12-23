// Builds crates/server/assets/core/brand-marks.js from Simple Icons at one pinned commit.
// usage: curl -sfLo si.json https://raw.githubusercontent.com/simple-icons/simple-icons/<SHA>/data/simple-icons.json
//        node scripts/vendor-brand-marks.mjs si.json crates/server/assets/core/brand-marks.js
// To add a brand: add a row to LIST (only titles Simple Icons has), run it, commit the output.
import fs from 'node:fs';
const SHA = 'e3b386971d784df2da5144b592cdda58c4fb1c75';
const TAG = '16.40.0';
const [, , jsonPath, outPath] = process.argv;
const all = JSON.parse(fs.readFileSync(jsonPath, 'utf8'));

// [Simple Icons title, kind, aliases (extra names), domain labels, IATA codes, fill override]
const LIST = [
  // airlines
  ['Lufthansa', 'air', [], ['lufthansa'], ['LH']],
  ['easyJet', 'air', ['easy jet'], ['easyjet'], ['U2', 'EC', 'DS']],
  ['Ryanair', 'air', [], ['ryanair'], ['FR', 'RK']],
  ['KLM', 'air', ['klm royal dutch airlines'], ['klm'], ['KL']],
  ['Air France', 'air', [], ['airfrance'], ['AF']],
  ['British Airways', 'air', [], ['britishairways', 'ba'], ['BA']],
  ['Turkish Airlines', 'air', ['turkish', 'thy'], ['turkishairlines'], ['TK']],
  ['Emirates', 'air', [], ['emirates'], ['EK']],
  ['Qatar Airways', 'air', ['qatar'], ['qatarairways'], ['QR']],
  ['United Airlines', 'air', ['united'], ['united'], ['UA']],
  ['Delta', 'air', ['delta air lines', 'delta airlines'], ['delta'], ['DL']],
  ['American Airlines', 'air', ['american'], ['aa'], ['AA']],
  ['Iberia', 'air', [], ['iberia'], ['IB']],
  ['Wizz Air', 'air', ['wizz', 'wizzair'], ['wizzair'], ['W6', 'W4', 'W9', '5W']],
  ['Norwegian', 'air', ['norwegian air shuttle'], ['norwegian'], ['DY', 'D8']],
  ['LOT Polish Airlines', 'air', ['lot'], ['lot'], ['LO']],
  ['Etihad Airways', 'air', ['etihad'], ['etihad'], ['EY']],
  ['Singapore Airlines', 'air', [], ['singaporeair'], ['SQ']],
  ['Air Canada', 'air', [], ['aircanada'], ['AC']],
  ['Air India', 'air', [], ['airindia'], ['AI']],
  ['Qantas', 'air', [], ['qantas'], ['QF']],
  ['Pegasus Airlines', 'air', ['pegasus'], ['flypgs'], ['PC']],
  ['Japan Airlines', 'air', ['jal'], ['jal'], ['JL']],
  ['ANA', 'air', ['all nippon airways'], ['ana'], ['NH']],
  ['Air China', 'air', [], ['airchina'], ['CA']],
  ['China Eastern Airlines', 'air', ['china eastern'], ['ceair'], ['MU']],
  ['China Southern Airlines', 'air', ['china southern'], ['csair'], ['CZ']],
  ['AirAsia', 'air', [], ['airasia'], ['AK', 'D7', 'FD']],
  ['avianca', 'air', [], ['avianca'], ['AV']],
  ['JetBlue', 'air', [], ['jetblue'], ['B6']],
  ['Southwest Airlines', 'air', ['southwest'], ['southwest'], ['WN']],
  ['TUI', 'air', ['tuifly', 'tui fly'], ['tui', 'tuifly'], ['X3', 'BY', 'OR', 'TB']],
  // parcel carriers and post
  ['DHL', 'post', ['dhl paket', 'dhl express'], ['dhl'], [], '#D40511'],
  ['Deutsche Post', 'post', [], ['deutschepost'], [], '#000000'],
  ['DPD', 'post', [], ['dpd'], []],
  ['UPS', 'post', ['united parcel service'], ['ups'], []],
  ['FedEx', 'post', [], ['fedex'], []],
  ['Hermes', 'post', ['hermes germany', 'myhermes'], ['myhermes', 'hermesworld'], []],
  ['USPS', 'post', [], ['usps'], []],
  // shops
  ['Zalando', 'shop', [], ['zalando'], []],
  ['Otto', 'shop', [], ['otto'], []],
  ['eBay', 'shop', [], ['ebay'], []],
  ['MediaMarkt', 'shop', ['media markt'], ['mediamarkt'], []],
  ['Saturn', 'shop', [], ['saturn'], []],
  ['IKEA', 'shop', [], ['ikea'], []],
  ['Apple', 'shop', ['apple store'], ['apple'], []],
  ['Nike', 'shop', [], ['nike'], []],
  ['Adidas', 'shop', [], ['adidas'], []],
  ['Puma', 'shop', [], ['puma'], []],
  ['New Balance', 'shop', [], ['newbalance'], []],
  ['Reebok', 'shop', [], ['reebok'], []],
  ['The North Face', 'shop', ['north face'], ['thenorthface'], []],
  ['Under Armour', 'shop', [], ['underarmour'], []],
  ['Zara', 'shop', [], ['zara'], []],
  ['H&M', 'shop', ['hm'], ['hm'], []],
  ['Uniqlo', 'shop', [], ['uniqlo'], []],
  ['Etsy', 'shop', [], ['etsy'], []],
  ['AliExpress', 'shop', ['ali express'], ['aliexpress'], []],
  ['Kaufland', 'shop', [], ['kaufland'], []],
  ['Lidl', 'shop', [], ['lidl'], []],
  ['REWE', 'shop', [], ['rewe'], []],
  ['EDEKA', 'shop', [], ['edeka'], []],
  ['dm', 'shop', ['dm drogerie markt'], ['dm'], []],
  ['Rossmann', 'shop', [], ['rossmann'], []],
  ['Galaxus', 'shop', [], ['galaxus'], []],
  ['Allegro', 'shop', [], ['allegro'], []],
  ['Vinted', 'shop', [], ['vinted'], []],
  ['Kleinanzeigen', 'shop', ['ebay kleinanzeigen'], ['kleinanzeigen'], []],
  ['Target', 'shop', [], ['target'], []],
  ['Tesco', 'shop', [], ['tesco'], []],
  ['Carrefour', 'shop', [], ['carrefour'], []],
  ['Samsung', 'shop', [], ['samsung'], []],
  ['Xiaomi', 'shop', [], ['xiaomi', 'mi'], []],
  ['Lenovo', 'shop', [], ['lenovo'], []],
  ['Dell', 'shop', [], ['dell'], []],
  ['Bose', 'shop', [], ['bose'], []],
  ['Sennheiser', 'shop', [], ['sennheiser'], []],
  ['PlayStation', 'shop', ['playstation store'], ['playstation'], []],
  // stays, travel, rail
  ['Booking.com', 'stay', ['booking'], ['booking'], []],
  ['Airbnb', 'stay', [], ['airbnb'], []],
  ['Hilton', 'stay', [], ['hilton'], []],
  ['Marriott', 'stay', [], ['marriott'], []],
  ['Expedia', 'stay', [], ['expedia'], []],
  ['trivago', 'stay', [], ['trivago'], []],
  ['Hotels.com', 'stay', [], ['hotels'], []],
  ['Deutsche Bahn', 'rail', ['db', 'bahn'], ['bahn'], []],
  ['SNCF', 'rail', [], ['sncf', 'sncf-connect'], []],
  ['ÖBB', 'rail', ['oebb'], ['oebb'], []],
  // payment
  ['Visa', 'pay', [], ['visa'], []],
  ['MasterCard', 'pay', [], ['mastercard'], []],
  ['American Express', 'pay', ['amex'], ['americanexpress'], []],
  ['PayPal', 'pay', [], ['paypal'], []],
  ['Apple Pay', 'pay', [], [], []],
  ['Google Pay', 'pay', [], [], []],
  ['Klarna', 'pay', [], ['klarna'], [], '#000000'],
  ['Discover', 'pay', [], ['discover'], []],
  ['Diners Club', 'pay', ['diners'], ['dinersclub'], []],
  ['JCB', 'pay', [], ['jcb'], []],
];

// Simple Icons' titleToSlug (sdk): replacements, then strip diacritics and everything but a-z0-9.
const slugOf = title => title.toLowerCase()
  .replace(/\+/g, 'plus').replace(/\./g, 'dot').replace(/&/g, 'and')
  .replace(/đ/g, 'd').replace(/ħ/g, 'h').replace(/ı/g, 'i').replace(/ĸ/g, 'k').replace(/ŀ/g, 'l').replace(/ł/g, 'l').replace(/ß/g, 'ss').replace(/ŧ/g, 't')
  .normalize('NFD').replace(/[̀-ͯ]/g, '').replace(/[^a-z0-9]/g, '');

const lum = hex => {
  const c = [0, 2, 4].map(i => parseInt(hex.slice(i, i + 2), 16) / 255).map(v => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
};
const contrast = (a, b) => (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);

const rows = [];
let missing = 0;
for (const [title, kind, aliases, domains, iata, fill] of LIST) {
  const entry = all.find(i => i.title === title);
  if (!entry) { console.error('not in Simple Icons:', title); missing++; continue; }
  const slug = entry.slug || slugOf(title);
  const res = await fetch(`https://raw.githubusercontent.com/simple-icons/simple-icons/${SHA}/icons/${slug}.svg`);
  if (res.status !== 200) { console.error('HTTP', res.status, slug); missing++; continue; }
  const svg = await res.text();
  if (!svg.includes('viewBox="0 0 24 24"')) throw new Error(`viewBox ${slug}`);
  const ds = [...svg.matchAll(/<path d="([^"]+)"/g)].map(m => m[1]);
  if (ds.length !== 1 || /[^0-9a-zA-Z.\-\s,]/.test(ds[0])) throw new Error(`path ${slug}`);
  const hex = `#${entry.hex.toUpperCase()}`;
  const L = lum(entry.hex);
  // A white tile in both themes. A mark too light for white sits on its own colour (the brand norm for DHL,
  // Deutsche Post, Klarna); a near-white mark is drawn near-black.
  let tile = '', ink = hex;
  if (L > 0.85) ink = '#111111';
  else if (contrast(L, 1) < 2.6) { tile = hex; ink = fill || (contrast(L, 0) > contrast(L, 1) ? '#000000' : '#FFFFFF'); }
  else if (fill) ink = hex;
  if (title === 'Singapore Airlines') { tile = ''; ink = '#00266B'; } // gold on white is unreadable; their navy reads as the brand
  rows.push({ slug, title, kind, aliases, domains, iata, ink, tile, d: ds[0] });
}
const q = s => JSON.stringify(s);
const body = rows.map(r => `  ${q(r.slug)}: { name: ${q(r.title)}, kind: ${q(r.kind)}, ink: ${q(r.ink)}${r.tile ? `, tile: ${q(r.tile)}` : ''}${r.aliases.length ? `, aliases: ${q(r.aliases)}` : ''}${r.domains.length ? `, domains: ${q(r.domains)}` : ''}${r.iata.length ? `, iata: ${q(r.iata)}` : ''},\n    d: ${q(r.d)} },`).join('\n');
const out = `// Brand marks from Simple Icons ${TAG} (CC0 1.0), path data copied 1:1 from icons/<slug>.svg at commit
// ${SHA} (https://github.com/simple-icons/simple-icons). Generated by scripts/vendor-brand-marks.mjs; do not edit by hand.
// The icons are CC0, the marks themselves stay trademarks of their owners: shown only to name the brand.
// ink = the mark's colour (the brand hex from Simple Icons); tile = a background where the brand hex is too light
// for a white tile. kind: air, post, shop, stay, rail, pay. Lookup and drawing live in core/brand-logos.js.
export const MARKS = {
${body}
};
`;
fs.writeFileSync(outPath, out);
console.log('icons', rows.length, 'missing', missing, 'bytes', out.length);
