// The flights card: one row per flight like the top of a boarding pass (time, line, time), out and back as two pages like the
// questions of a question card (dots, "1/2", on and back), and the booking sheet with a ticket per leg. The picked row opens and says what else is known (number, plane, bags).
// What moves from one drawing to the next carries data-flip (core/blocks.js, glide); see core/blocks.js for the rules.
import { esc } from './ui.js';
import { t } from './i18n.js';
import { svg } from './icons.js';
import { logoHtml } from './brand-logos.js';

// Prices are display strings. Compare only like currencies, in integer cents. A range or a
// qualifier ("from", "per person", etc.) is not a fare we can use for a booking.
export function fare(text) {
  const match = /^([+])?\s*(€|EUR|USD|\$|GBP|£|CHF)?\s*(\d+(?:[.,]\d{1,2})?|\d{1,3}(?:\.\d{3})+(?:,\d{1,2})?|\d{1,3}(?:,\d{3})+(?:\.\d{1,2})?)\s*(€|EUR|USD|\$|GBP|£|CHF)?$/i.exec(String(text).trim());
  if (!match || !!match[2] === !!match[4]) return null;
  const symbol = (match[2] || match[4]).toUpperCase();
  const currency = ({ EUR: '€', GBP: '£' })[symbol] || symbol;
  const amount = match[3].replace(/[.,](?=\d{3})/g, '').replace(',', '.');
  const cents = Math.round(Number(amount) * 100);
  return Number.isSafeInteger(cents) ? { cents, currency, extra: !!match[1] } : null;
}
export const money = ({ cents, currency }) => {
  const digits = cents % 100 ? 2 : 0;
  const amount = (cents / 100).toLocaleString(t('de-DE', 'en-GB'), { minimumFractionDigits: digits, maximumFractionDigits: digits });
  return t(`${amount} ${currency}`, currency.length === 1 ? `${currency}${amount}` : `${currency} ${amount}`);
};
/** "249 € (hin + zurück)" → "249 €": most portals name one price for both ways. Null when it does not say so. */
function bothWays(text) {
  const price = /^(.+?)[\s,·(]*(?:(?:für|for)\s+)?(?:hin-?\s*(?:\+|&|und|\/|-|–)\s*(?:zurück|rück(?:flug)?)|round[\s-]?trip|return)\)?$/i.exec(String(text ?? '').trim())?.[1];
  return price && fare(price) && !fare(price).extra ? price : null;
}
/** A plain fare is written like the total under it ("318 EUR" and "€262" in one card read as two prices); other words stay. */
const written = text => { const price = fare(text); return price ? `${price.extra ? '+' : ''}${money(price)}` : text; };
const quoteOf = text => { const both = bothWays(text), price = fare(both ?? text); return price && { ...price, both: !!both }; };
export const priceUnknown = () => t('Preis unbekannt', 'Price unknown');

const pickOf = (leg, view, i) => leg.rows[view?.pick?.[i]] ? view.pick[i] : 0;
const stepOf = (card, view) => card.legs[1] && view.step === 1 ? 1 : 0;
/**
 * The fare of the Orbi's own outbound flight, when it and all returns name one price for both ways. A portal lists the returns
 * for that flight with the price of the whole trip, so a return costs extra what it is above it. Else null.
 */
function tripBase(card) {
  if (card.legs.length < 2) return null;
  const base = quoteOf(card.legs[0].rows[pickOf(card.legs[0], card.view, 0)].price), backs = card.legs[1].rows.map(row => quoteOf(row.price)).filter(quote => quote?.both);
  return base?.both && backs.length && backs.every(quote => quote.currency === base.currency && quote.cents >= base.cents) ? base : null;
}
/** How many travel: 1 only when the card says so plainly, 0 when it does not say a number. */
const travellers = pax => {
  const text = String(pax ?? ''), numbers = (text.match(/\d+/g) || []).map(Number), all = numbers.reduce((a, b) => a + b, 0);
  const more = /[,+&]|\bund\b|\band\b|kind|child|baby|infant|säugling/i.test(text);
  return !more && (/^\s*(ein|eine|one)\s/i.test(text) && !numbers.length || all === 1) ? 1 : all > 1 ? all : 0;
};
/** The cents of a pair of fares. `way` says how two bare fares read: 'once' = one price stands at both, 'sum' = each has its own. */
function pairCents([out, back], two, way) {
  if (!out || out.extra || out.cents <= 0) return null;
  if (!two) return out.cents;
  if (back?.currency !== out.currency) return null;
  if (back.extra) return out.cents + back.cents;
  if (out.both !== back.both) return null;
  // Returns below the price of the way out belong to other offers: what this pair costs stands nowhere.
  if (out.both || way === 'once') return out.cents === back.cents ? out.cents : null;
  return way === 'sum' ? out.cents + back.cents : null;
}
/**
 * The picked flights and what they cost together: `total` is a price, or null when it cannot be told. For one traveller the
 * words of the fares may be enough ("hin + zurück", "+20 €"). Else the card has to prove how its fares read: the total it
 * names must follow from the flights it picked itself ("ab 418 €": from its cheapest ones), per head or for all, and the same
 * reading then holds for another pick.
 */
function selection(card, view) {
  const two = card.legs.length > 1, pick = by => card.legs.map((leg, i) => leg.rows[pickOf(leg, by, i)]), base = tripBase(card);
  const quotes = list => { const [out, back] = list.map(row => quoteOf(row.price)); return base && out?.both && back?.both ? [out, { ...back, both: false, extra: true, cents: back.cents - base.cents }] : [out, back].slice(0, list.length); };
  const rows = pick(view), now = quotes(rows), [, least, sum] = /^(ab\s+|from\s+)?(.*)$/is.exec(String(card.total ?? '').trim()), worth = (row, i) => { const cents = quoteOf(row.price)?.cents; return cents || (i && cents === 0 ? 0 : Infinity); }; // an included way back costs nothing
  const first = quotes(least ? card.legs.map((leg, i) => leg.rows.reduce((a, b) => (worth(b, i) < worth(a, i) ? b : a))) : pick(card.view)), stated = quoteOf(sum), heads = travellers(card.pax);
  const notation = list => list.map(quote => `${quote?.both}`).join();
  let cents = null;
  if (heads === 1 && (!two || now[1]?.extra || (now[0]?.both && now[1]?.both))) cents = pairCents(now, two);
  else if (stated && !stated.extra && now[0]?.currency === stated.currency && first[0]?.currency === stated.currency && notation(first) === notation(now)) {
    const readings = ['once', 'sum'].flatMap(way => [...new Set([1, heads || 1])].map(times => ({ way, times })));
    const sums = new Set(readings.filter(({ way, times }) => pairCents(first, two, way) * times === stated.cents).map(({ way, times }) => { const sum = pairCents(now, two, way); return sum && sum * times; }));
    if (sums.size === 1) [cents] = sums;
  }
  // The returns were priced with the Orbi's own outbound flight: with one at another price the sum is close, not exact.
  const price = cents && Number.isSafeInteger(cents) ? money({ cents, currency: now[0].currency }) : null;
  return { rows, total: price && base && now[0].cents !== base.cents ? t(`ca. ${price}`, `about ${price}`) : price };
}
const totalUnknown = () => t('Gesamtpreis unbekannt', 'Total unknown');
/** "3 h 30 min", "3h05", "3:05 h", "ca. 45 Min." in minutes; Infinity when it says something else. */
function minutes(value) {
  const text = String(value).trim().replace(/^(?:ca\.?|etwa|about|~)\s*/i, '');
  const m = /^(\d+):(\d\d)(?:\s*(?:h|std\.?))?$/i.exec(text) || /^(\d+)\s*(?:h|std\.?|stunden?|hours?)(?:\s*(\d+)\s*(?:min\.?|minuten|minutes|m)?)?$/i.exec(text) || /^()(\d+)\s*(?:min\.?|minuten|minutes|m)$/i.exec(text);
  return m && (Number(m[1] || 0) * 60 + Number(m[2] || 0)) || Infinity;
}

// ---------------------------------------------------------------- what a flight says about itself
/** "München → Lissabon" as its two ends, else null. */
const citiesOf = route => { const ends = String(route).split(/\s*(?:→|➔|⟶|->)\s*/).filter(Boolean); return ends.length === 2 ? ends : null; };
/** The airport code in "MUC", "München (MUC)" or "MUC Terminal 2", else ''. */
const codeOf = text => /(?:^|[^A-Za-z])([A-Z]{3})(?![A-Za-z])/.exec(String(text ?? ''))?.[1] || '';
/** "08:30+1" lands a day later: the time and the small "+1" beside it. "08:30 Uhr" is the time alone. */
function clockOf(value) {
  const text = String(value).trim().replace(/(\d)\s*Uhr\b/i, '$1'), m = /^(.*\d)\s*\(?(\+\d)(?:\s*(?:Tage?|days?))?\)?$/.exec(text);
  return m ? `${esc(m[1])}<sup>${m[2]}</sup>` : esc(text);
}
/** "1 Stopp (Amsterdam)", "1 Stopp in Amsterdam" → how many, the short words for the line and where. Words without a number are one stop,
 *  unless they say that there is none. */
export function stopsOf(text) {
  const all = String(text ?? '').trim();
  const m = /^(.*?)\s*\((.+)\)$/.exec(all) || /^(\d+\s*(?:[Zz]wischen)?(?:[Ss]topps?|[Ss]tops?|[Uu]mstiege?))(?!\p{L})\s*[,:·–-]?\s*(?:(?:in|über|via)\s+)?(\p{Lu}.*)$/u.exec(all), short = m ? m[1] : all, number = /^\d+/.exec(short)?.[0];
  const count = number ? Number(number) : !short || /^(direkt|direct|non-?\s?stop|ohne|kein|no\b|without)/i.test(short) ? 0 : 1;
  return { count: Math.min(3, count), short, via: count && /^\p{L}/u.test(m?.[2] || '') ? m[2] : '' }; // "Direkt (A320)", "1 Stopp (2 h)" name no place
}
/** The way between two times: how long above the line, the stops as rings on it and in words below. */
const wayHtml = f => {
  const { count, short } = stopsOf(f.stops);
  return `<span class="blk-way"><span>${esc(f.dur)}</span><span class="blk-way__line" aria-hidden="true">${'<i></i>'.repeat(count)}${svg('plane', 13)}</span><span class="${count ? '' : 'is-direct'}">${esc(short)}</span></span>`;
};
const airLogo = (f, cls) => logoHtml({ code: f.code, name: f.airline, kinds: ['air'] }, { cls, letter: f.code, color: f.color });
const airLine = f => [f.airline, f.no, stopsOf(f.stops).via && t(`über ${stopsOf(f.stops).via}`, `via ${stopsOf(f.stops).via}`)].filter(Boolean).map(esc).join(' · ');
const pair = (label, value) => (value ? `<div><dt>${label}</dt><dd>${esc(value)}</dd></div>` : '');
/** Only what the row does not show already. */
function moreHtml(f, leg, cls, key) {
  const place = text => (text && text !== codeOf(text) ? text : '');
  const facts = [
    pair(t('Von', 'From'), place(f.from)), pair(t('Nach', 'To'), place(f.to)), pair(t('Abflug', 'Departure'), f.date && f.date !== leg.date ? f.date : ''),
    pair(t('Klasse', 'Class'), f.cls && f.cls !== cls ? f.cls : ''), pair(t('Flugzeug', 'Aircraft'), f.plane), pair(t('Gepäck', 'Baggage'), f.bags),
  ].join('');
  return facts ? `<dl class="blk-flight__more" data-flip="more${key}" data-flip-fold>${facts}</dl>` : '';
}
const BADGES = { best: ['accent', () => t('Empfohlen', 'Recommended')], cheap: ['success', () => t('Günstigster', 'Cheapest')], fast: ['default', () => t('Schnellster', 'Fastest')] };
/**
 * The badges of a leg, as flight → badge: each stands on one flight at most, and a flight has one at most. "Empfohlen" is the
 * flight the Orbi put first, unless all prices and times are known and that one is far off in price, time and stops together. The other two have to
 * beat it: nothing is "Günstigster" at the price of the recommended flight, or "Schnellster" in the same time. Where a price
 * or a time cannot be read, nothing is said about the cheapest or the fastest.
 */
export function badgesOf(card, step) {
  const leg = card.legs[step], found = new Map();
  if (leg.rows.length < 2) return found;
  const rows = leg.rows.map((f, i) => ({ i, price: quoteOf(f.price), time: minutes(f.dur), stops: stopsOf(f.stops).count }));
  // A zero return (included) can be compared with a supplement. Two other amounts need the same basis: a fare and a surcharge
  // alone, or a price for one way and one for both, say nothing about each other.
  const priced = rows.every(({ price }) => price && price.currency === rows[0].price?.currency && (step || (!price.extra && price.cents > 0)))
    && new Set(rows.filter(r => r.price.cents > 0).map(r => `${r.price.extra}${r.price.both}`)).size <= 1;
  const timed = rows.every(r => Number.isFinite(r.time));
  // A supplement counts on top of the way out: "+20 €" is little beside 300 €. Without a price there it says nothing about its weight.
  const added = priced && rows.some(r => r.price.extra || !r.price.cents), base = added ? quoteOf(card.legs[0].rows[0].price)?.cents || 0 : 0;
  const pay = r => (priced ? base + r.price.cents : 0), time = r => (timed ? r.time : 0);
  const low = Math.min(...rows.map(pay)) || 1, short = Math.min(...rows.map(time)) || 1;
  // Twice the time weighs half as much as twice the price, and a stop 15 % of the price.
  const cost = r => (added && !base ? 1 : pay(r) / low) + 0.5 * time(r) / short + 0.15 * r.stops;
  const better = (a, b) => (cost(b) < cost(a) ? b : a), first = rows[pickOf(leg, card.view, step)], top = rows.reduce(better);
  // The Orbi may know what the user wants (an evening flight): its tip stands unless it is far off.
  const best = !priced || !timed || (added && !base) || cost(first) <= cost(top) * 1.4 ? first : top;
  found.set(best.i, 'best');
  for (const [kind, by] of [['cheap', pay], ['fast', time]]) {
    const ahead = rows.filter(r => by(r) < by(best)), most = Math.min(...ahead.map(by));
    const winner = ahead.length && ahead.filter(r => by(r) === most).reduce(better); // of two equal ones the better one
    if (winner && !found.has(winner.i)) found.set(winner.i, kind);
  }
  return found;
}
const badgeHtml = kind => (kind ? `<span class="chip chip--soft chip--${BADGES[kind][0]} blk-flight__badge">${BADGES[kind][1]()}</span>` : '');
/** `key` names the row across drawings. `was`: the row that was the picked one until now. */
function flightRow({ f, i }, leg, card, { key, picked, fresh, was, badge, price }) {
  const end = (time, place, cls) => `<span class="blk-flight__end ${cls}"><b>${clockOf(time)}</b>${codeOf(place) ? `<span>${codeOf(place)}</span>` : ''}</span>`;
  return `<li class="blk-flight${picked ? ' is-picked' : ''}${fresh ? ' is-fresh' : ''}${was ? ' was-picked' : ''}" data-flip="row${key}">${picked ? `<i class="blk-flight__ring" data-flip="ring${key}" data-flip-fold="shell" aria-hidden="true"></i>` : ''}
    <button type="button" class="blk-flight__row" data-pick="${i}" aria-pressed="${picked}">
      ${airLogo(f, 'blk-logo')}
      ${end(f.dep, f.from, '')}${wayHtml(f)}${end(f.arr, f.to, 'is-last')}
      <b class="blk-money blk-flight__price${quoteOf(f.price) ? ' is-price' : ''}">${esc(price)}</b>
      <span class="blk-flight__air"><span>${airLine(f)}</span>${badgeHtml(badge)}</span>
      <span class="blk-flight__radio" aria-hidden="true">${svg('check', 11)}</span>
    </button>${picked ? moreHtml(f, leg, card.cls, key) : ''}</li>`;
}

/** Rows shown before "Alle N Flüge zeigen". */
const SHOWN = 5;
function flights(card, view) {
  const step = stepOf(card, view), leg = card.legs[step], pick = pickOf(leg, view, step);
  const two = card.legs.length > 1, { total } = selection(card, view), base = step ? tripBase(card) : null;
  const rows = leg.rows.map((f, i) => ({ f, i })), badges = badgesOf(card, step);
  // A short list keeps the picked flight and the ones with a badge in sight.
  const all = view.rows?.[step] || rows.length <= SHOWN + 1;
  const seen = all ? rows : rows.filter((r, at) => at < SHOWN || r.i === pick || badges.has(r.i));
  const priceOf = f => { const quote = base && quoteOf(f.price); return quote?.both ? `+${money({ ...quote, cents: quote.cents - base.cents })}` : written(bothWays(f.price) ?? (f.price || priceUnknown())); };
  const ways = [t('Hinflug', 'Outbound'), t('Rückflug', 'Return')], forTrip = !base && leg.rows.some(f => bothWays(f.price));
  const about = [esc(leg.date), esc(card.pax), esc(card.cls), forTrip ? t('Preise hin und zurück', 'Round-trip prices') : ''].filter(Boolean).join(' · ');
  const sum = `<div aria-live="polite"><span class="blk-label">${two ? t('Hin und zurück', 'Round trip') : t('Gesamt', 'Total')}</span><b class="blk-money${total ? '' : ' is-unknown'}" data-roll="total">${esc(total || totalUnknown())}</b></div>`;
  const book = `<button type="button" class="btn primary" data-book="1">${t('Buchen', 'Book')}</button>`;
  const foot = two ? `<div class="blk-pager" data-flip="pager"><div class="blk-pages" role="group" aria-label="${t('Hin- und Rückflug', 'Outbound and return')}">${ways.map((way, i) => `<button type="button" class="blk-pages__dot" data-step="${i}" data-flip="page${i}" data-flip-size aria-label="${way}"${i === step ? ' aria-current="step"' : ''}></button>`).join('')}</div>
      <span class="blk-pages__count" aria-hidden="true"><b>${step + 1}</b>/2</span><div class="blk-pager__acts">${step ? `<button type="button" class="btn quiet" data-step="0" data-flip="back">${t('Zurück', 'Back')}</button>${book}` : `<button type="button" class="btn primary" data-step="1">${t('Weiter', 'Continue')}</button>`}</div></div>` : '';
  return `<div class="blk-card blk-flights">
    <div class="blk-flight__list" data-flip="list" data-flip-grow${view.turn ? ` data-flip-turn="${view.turn}"` : ''}><div class="blk-flight__page">
      <div class="blk-head"><div><b class="blk-head__title">${two ? `${ways[step]}<span>${esc(leg.route)}</span>` : esc(leg.route)}</b><span class="blk-head__sub">${about}</span></div></div>
      <ul class="blk-list">${seen.map(r => { const key = `${step}:${r.i}`; return flightRow(r, leg, card, { key, picked: r.i === pick, fresh: view.fresh === key, was: view.was === key, badge: badges.get(r.i), price: priceOf(r.f) }); }).join('')}</ul>
      <div class="blk-flight__links" data-flip="links${step}">${seen.length === rows.length ? '' : `<button type="button" class="blk-more" data-rows="1">${t(`Alle ${rows.length} Flüge zeigen`, `Show all ${rows.length} flights`)} ${svg('chevd', 12)}</button>`}<button type="button" class="blk-more" data-search="1">${svg('search', 12)} ${t('Weitere Flüge suchen', 'Find more flights')}</button></div>
    </div></div>
    <div class="blk-total blk-flight__summary${two ? ' blk-flight__summary--trip' : ''}" data-flip="total">${sum}${two ? '' : book}</div>${foot}</div>`;
}

// ---------------------------------------------------------------- the booking sheet: a ticket per leg
/** `priced`: the sheet has no total, so every ticket says its own price. */
function ticket(f, leg, card, priced) {
  const cities = citiesOf(leg.route) || [], from = codeOf(f.from), to = codeOf(f.to), codes = from && to;
  const end = (code, city, time, cls) => `<div class="${cls}"><b>${codes ? code : clockOf(time)}</b><span>${codes ? `${clockOf(time)}` : esc(city || '')}</span></div>`;
  return `<section class="blk-pass${codes ? '' : ' blk-pass--times'}" aria-label="${esc(leg.route)}">
    <header>${airLogo(f, 'blk-logo blk-logo--sm')}<b>${esc(f.airline)}</b>${f.no ? `<span>${esc(f.no)}</span>` : ''}</header>
    <div class="blk-pass__way">${end(from, cities[0], f.dep, '')}${wayHtml(f)}${end(to, cities[1], f.arr, 'is-last')}</div>
    <dl class="blk-pass__stub">${pair(t('Datum', 'Date'), f.date || leg.date)}${pair(t('Klasse', 'Class'), f.cls || card.cls)}${pair(t('Reisende', 'Travellers'), card.pax)}${pair(t('Umstieg', 'Change'), stopsOf(f.stops).via)}${pair(t('Gepäck', 'Baggage'), f.bags)}${pair(t('Preis', 'Price'), priced ? f.price || priceUnknown() : '')}</dl></section>`;
}
function flightsAct({ card, view, d, ask, send, redraw }) {
  const step = stepOf(card, view);
  if (d.step) {
    if (Number(d.step) !== step) view.turn = step ? 'back' : 'next';
    view.step = Number(d.step);
    redraw();
    view.turn = null;
    return;
  }
  if (d.rows) view.rows = { ...view.rows, [step]: true };
  else if (d.search) return send(`${t('Such weitere Flüge für', 'Find more flights for')} ${card.pax} · ${card.cls}\n${card.legs.map(l => `${l.route} · ${l.date}`).join('\n')}`);
  else if (d.pick) {
    const i = Number(d.pick), last = pickOf(card.legs[step], view, step), changed = i !== last;
    view.pick = { ...view.pick, [step]: i };
    // The plane flies along the line of a newly picked flight: once, not again when the chat is drawn anew.
    if (changed) Object.assign(view, { fresh: `${step}:${i}`, was: `${step}:${last}` });
    redraw();
    view.fresh = view.was = null;
    return;
  } else if (d.book) {
    const { rows, total } = selection(card, view);
    const lines = rows.map((f, i) => [card.legs[i].route, f.date || card.legs[i].date, f.no || f.airline, `${f.dep}–${f.arr}`, f.cls || card.cls, f.price || priceUnknown()].join(' · '));
    return ask({
      title: rows.length > 1 ? t('Flüge buchen', 'Book flights') : t('Flug buchen', 'Book flight'),
      body: rows.map((f, i) => ticket(f, card.legs[i], card, !total)).join(''),
      wish: t('Wunsch, z. B. Fensterplatz', 'Request, e.g. window seat'), total: total || totalUnknown(), button: t('Buchen', 'Book'),
      text: wish => [t(`Bitte buch für ${card.pax}:`, `Please book for ${card.pax}:`), ...lines, total ? `${t('Gesamt', 'Total')}: ${total}` : totalUnknown(), ...(wish ? [`${t('Wunsch', 'Request')}: ${wish}`] : [])].join('\n'),
    });
  } else return;
  redraw();
}

export const DRAW = { flights };
export const ACT = { flights: flightsAct };
