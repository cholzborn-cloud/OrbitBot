// The calendar card: every appointment of an answer in one card. One day is a leaf of a wall calendar with its list; several
// days get a week (or month) to look at, their appointments below, and a page per week (or month).
// See core/blocks.js for the rules (CSP, escaping, requests).
import { esc } from './ui.js';
import { lang, t } from './i18n.js';
import { svg } from './icons.js';
import { dataC } from './blocks.js';

// ---------------------------------------------------------------- dates: an ISO day ("2026-12-18") is midnight UTC, so no clock change moves it
const DAY = 864e5, ISO = /^\d{4}-\d\d-\d\d$/;
const at = iso => Date.parse(`${iso}T00:00:00Z`);
const isoOf = time => new Date(time).toISOString().slice(0, 10);
const plus = (iso, days) => isoOf(at(iso) + days * DAY);
const weekday = iso => (new Date(at(iso)).getUTCDay() + 6) % 7; // Monday is 0
const earlier = (a, b) => [a, b].sort()[0], later = (a, b) => [a, b].sort()[1];
const monday = iso => plus(iso, -weekday(iso));
const localToday = () => { const now = new Date(); return isoOf(Date.UTC(now.getFullYear(), now.getMonth(), now.getDate())); };
/** One date format in the language the card is drawn in (speak in i18n.js), so it is chosen with each date and not once for the page. */
const format = options => { const made = {}, f = () => (made[lang] ||= new Intl.DateTimeFormat(lang === 'en' ? 'en-GB' : 'de-DE', { ...options, timeZone: 'UTC' })); return { one: iso => f().format(at(iso)), range: (a, b) => f().formatRange(at(a), at(b)).replace(/\s*–\s*/, ' – ').replace(/^(\d+\.?) – (?=\d)/, '$1–') }; };
const SHORT = format({ weekday: 'short' }), LONG = format({ weekday: 'long', day: 'numeric', month: 'long' }), DATE = format({ day: 'numeric', month: 'short' });
const SPAN = format({ day: 'numeric', month: 'long' }), SPAN_YEAR = format({ day: 'numeric', month: 'long', year: 'numeric' });
const MONTH = format({ month: 'long' }), MONTH_YEAR = format({ month: 'long', year: 'numeric' });
const short = iso => SHORT.one(iso).replace('.', '');

// ---------------------------------------------------------------- cards from before 2026-12-21: one card per day, the day as a text ("Fr., 18. Dez.")
const MONTHS = ['jan', 'feb', 'mär|mar|mrz', 'apr', 'mai|may', 'jun', 'jul', 'aug', 'sep', 'okt|oct', 'nov', 'dez|dec'].map(name => new RegExp(`^(?:${name})`, 'i'));
const DAYS = ['mo(?:n|ntag|nday)?', 'di(?:enstag)?|tue(?:sday)?', 'mi(?:ttwoch)?|wed(?:nesday)?', 'do(?:nnerstag)?|thu(?:rsday)?', 'fr(?:i|eitag|iday)?', 'sa(?:t|mstag|turday)?', 'so(?:nntag)?|sun(?:day)?'].map(name => new RegExp(`(?:^|[\\s,(])(?:${name})(?=[\\s.,)]|$)`, 'i'));
/** The date an old card's day names, or ''. Its year is the last one (up to next year) in which the weekday fits. */
export function dateOf(text, today = localToday()) {
  const iso = /\b\d{4}-\d\d-\d\d\b/.exec(text)?.[0];
  if (iso) return Number.isNaN(at(iso)) ? '' : iso;
  const [, day, name] = /(\d{1,2})\.\s?(\d{1,2})(?=\.|$)/.exec(text) || /(\d{1,2})\.?\s+([a-zäöü]{3,})/i.exec(text) || (/([a-z]{3,})\.?\s+(\d{1,2})\b/i.exec(text) || []).map((_, i, m) => m[[0, 2, 1][i]]);
  const month = /^\d/.test(name) ? Number(name) - 1 : MONTHS.findIndex(m => m.test(name || '')), wanted = DAYS.findIndex(d => d.test(text));
  if (month < 0 || month > 11 || wanted < 0) return '';
  for (let year = Number(today.slice(0, 4)) + 1, i = 0; i < 12; i++, year--) {
    const date = isoOf(Date.UTC(year, month, Number(day)));
    if (Number(date.slice(8)) === Number(day) && weekday(date) === wanted) return date;
  }
  return '';
}
/** An old time as "08:00" ("8 Uhr", "8.30"), '' for a whole day; any other text ("ab 14:00") stays as it was. */
function clockOf(text) {
  const plain = String(text ?? '').trim(), [, hour, minute = '00'] = /^(\d{1,2})(?:[:.](\d\d))?(?:\s*Uhr)?$/i.exec(plain) || [];
  return hour ? `${hour.padStart(2, '0')}:${minute}` : /^(ganzt|all.?day)/i.test(plain) ? '' : plain;
}
/** An old card as a new one; a day without a date ("Morgen") or without appointments keeps its text as `label` and stays a card of its own. */
function modern(card) {
  if (card.day == null) return card;
  const date = dateOf(String(card.day));
  const items = (card.items || []).map(({ from, to, ...rest }) => ({ ...rest, date, from: clockOf(from), to: clockOf(to) }));
  const { day, sub, ...rest } = card;
  return { ...rest, items, ...(date && items.length ? {} : { label: String(day) }) };
}
/**
 * The cards of one message with all its calendars in the first one: however an Orbi sends its days (a card for each, one
 * `botctl show` after the other), the user sees one card. A card that went into another leaves `null`, so every other card
 * keeps its place (data-card).
 */
export function joinCalendars(cards) {
  const list = cards.map(card => (card?.kind === 'block' && card.type === 'calendar' ? modern(card) : card));
  const dated = list.flatMap((card, i) => (card?.type === 'calendar' && card.label == null ? [i] : []));
  if (dated.length < 2) return list;
  const all = dated.map(i => list[i]), known = new Set(), titles = new Set(all.map(card => card.title || ''));
  const items = all.flatMap(card => card.items || []).filter(e => { const key = JSON.stringify([e.date, e.until, e.from, e.to, e.title]); return !known.has(key) && known.add(key); });
  const { title, free, afterText, ...first } = all[0], after = all.map(card => card.afterText).filter(Boolean).join('\n\n');
  // The sum of the revs rises with every change of any of them, so the view starts over (viewOf).
  const card = { ...first, rev: all.reduce((sum, one) => sum + (one.rev || 0), 0), items, ...(titles.size === 1 && title ? { title } : {}), ...(after ? { afterText: after } : {}) };
  return list.map((one, i) => (i === dated[0] ? card : dated.includes(i) ? null : one));
}

// ---------------------------------------------------------------- appointments and pages
const order = (a, b) => a.date.localeCompare(b.date) || (a.from || '').localeCompare(b.from || '');
const eventsOf = card => (card.items || []).filter(e => ISO.test(e.date) && !Number.isNaN(at(e.date))).map(e => ({ ...e, last: ISO.test(e.until) && e.until > e.date ? e.until : e.date })).sort(order);
/** Up to this many weeks are a page each; appointments spread over more make a page per month. */
export const WEEKS = 3;
export function pagesOf(events) {
  const weeks = [...new Set(events.map(e => monday(e.date)))];
  if (weeks.length <= WEEKS) return weeks.map(first => ({ first, last: plus(first, 6), month: false }));
  return [...new Set(events.map(e => e.date.slice(0, 7)))].map(name => {
    const first = `${name}-01`, next = new Date(at(first)); next.setUTCMonth(next.getUTCMonth() + 1);
    return { first, last: plus(isoOf(next.getTime()), -1), month: true };
  });
}
const within = (events, page) => events.filter(e => e.date <= page.last && e.last >= page.first);
/** The day of a page an appointment is listed under: its first, or the page's when it goes on from an earlier one. */
const dayOn = (e, page) => later(e.date, page.first);
/** The card opens where the next appointment is; when all are over, at the latest ones. */
const startOf = (pages, events, today) => { const i = pages.findIndex(page => page.last >= today && within(events, page).some(e => e.last >= today)); return i < 0 ? pages.length - 1 : i; };
const sheetOf = (view, pages, events, today) => Math.min(pages.length - 1, view.sheet ?? startOf(pages, events, today));

// ---------------------------------------------------------------- drawing
const count = n => (n === 1 ? t('1 Termin', '1 event') : t(`${n} Termine`, `${n} events`));
const thisYear = (iso, today) => iso.slice(0, 4) === today.slice(0, 4);
const nameOf = (page, today) => (page.month ? (thisYear(page.first, today) ? MONTH : MONTH_YEAR).one(page.first) : thisYear(page.first, page.last) ? (thisYear(page.first, today) ? SPAN : SPAN_YEAR).range(page.first, page.last) : `${SPAN.one(page.first)} – ${SPAN.one(page.last)}`); // a week over New Year needs no years
const nearby = (iso, today) => (iso === today ? t('Heute', 'Today') : iso === plus(today, 1) ? t('Morgen', 'Tomorrow') : iso === plus(today, -1) ? t('Gestern', 'Yesterday') : '');
/** "bis 6. Jan." of an appointment over several days, else nothing. */
const endOf = e => (e.to && e.to !== e.from && !untilOf(e) ? e.to : ''); // a reminder has one point in time: a `to` that repeats `from` is no end
const untilOf = e => (e.last && e.last > e.date ? `${t('bis', 'until')} ${DATE.one(e.last)}${e.to ? `, ${e.to}` : ''}` : '');
const hoursOf = e => (e.from ? [e.from, endOf(e)].filter(Boolean).join('–') : '');

function box(e, key, over, timed) {
  const sub = [timed ? hoursOf(e) : '', untilOf(e), e.where].filter(Boolean).map(esc).join(' · ');
  return `<div class="blk-event__box${over ? ' is-over' : ''}"${dataC(e.color)} data-flip="${key}" data-flip-leave><b>${esc(e.title)}</b>${sub ? `<span class="blk-sub">${sub}</span>` : ''}</div>`;
}
const leaf = (iso, now, flip = '') => `<span class="blk-leaf${flip ? ' blk-leaf--row' : ''}${now ? ' is-today' : ''}" aria-hidden="true"${flip ? ` data-flip="${flip}" data-flip-leave` : ''}><i>${esc(short(iso))}</i><b>${Number(iso.slice(8))}</b></span>`;

/** One day: its leaf, its name and the list, with a column for the times when there are any. */
function dayCard(card, events, today) {
  const iso = events[0]?.date, near = iso && nearby(iso, today), full = iso ? `${LONG.one(iso)}${thisYear(iso, today) ? '' : ` ${iso.slice(0, 4)}`}` : card.label;
  const items = events.length ? events : card.items || [], timed = items.some(e => e.from);
  const sub = [near ? full : '', card.free || (items.length ? count(items.length) : t('Keine Termine', 'No events'))].filter(Boolean).join(' · ');
  return `<div class="blk-card blk-cal"><div class="blk-who">${iso ? leaf(iso, iso === today) : `<span class="blk-who__icon">${svg('calendar', 18)}</span>`}<div><b>${esc(near || full)}</b><span class="blk-sub">${esc(sub)}</span></div></div>${items.length ? `
    <ul class="blk-list blk-cal__list${timed ? ' is-timed' : ''}">${items.map((e, i) => `<li class="blk-event">${timed ? `<span class="blk-event__time">${e.from ? `${esc(e.from)}${endOf(e) ? `<span class="blk-sub">${esc(endOf(e))}</span>` : ''}` : `<span class="blk-sub">${t('ganztägig', 'all day')}</span>`}</span>` : ''}${box(e, `e${i}`, false, false)}</li>`).join('')}</ul>` : ''}</div>`;
}

/** Appointments over several days lie as a band behind their days; one that overlaps another band gets a dot on each day instead. */
function bandsOf(events) {
  const bands = new Set();
  let end = '';
  for (const e of events) if (e.last > e.date && e.date > end) { bands.add(e); end = e.last; }
  return bands;
}
/** One week of the page: the bands, then its seven days (empty places outside the month). */
function week(monday, page, { events, bands, today, day }) {
  const inPage = iso => iso >= page.first && iso <= page.last, days = Array.from({ length: 7 }, (_, i) => plus(monday, i)), seen = days.filter(inPage);
  const band = [...bands].filter(e => e.date <= seen.at(-1) && e.last >= seen[0]).map(e => {
    const from = later(e.date, seen[0]), to = earlier(e.last, seen.at(-1));
    return `<i class="blk-cal__band${from > e.date ? ' is-from-before' : ''}${to < e.last ? ' goes-on' : ''}" data-l="${days.indexOf(from) / 7 * 100}" data-r="${100 - (days.indexOf(to) + 1) / 7 * 100}"${dataC(e.color)}></i>`;
  }).join('');
  return `<div class="blk-cal__week">${band}${days.map(iso => {
    if (!inPage(iso)) return '<span></span>';
    const on = events.filter(e => e.date <= iso && e.last >= iso), starts = on.filter(e => dayOn(e, page) === iso).length;
    const inner = `${page.month ? '' : `<small>${esc(short(iso))}</small>`}<b>${Number(iso.slice(8))}</b><span class="blk-cal__dots">${on.filter(e => !bands.has(e)).slice(0, 3).map(e => `<i${dataC(e.color)}></i>`).join('')}</span>`;
    const cls = `blk-cal__cell${iso === today ? ' is-today' : ''}${on.some(e => bands.has(e)) ? ' in-band' : ''}`;
    if (!starts) return `<span class="${cls}" aria-hidden="true">${inner}</span>`;
    return `<button type="button" class="${cls} has-events" data-day="${iso}" aria-pressed="${iso === day}" aria-label="${esc(`${LONG.one(iso)}, ${count(starts)}`)}">${iso === day ? '<i class="blk-cal__pick" data-flip="pick"></i>' : ''}${inner}</button>`;
  }).join('')}</div>`;
}
/** So many appointments of a page are shown at first; one or two more are not worth a tap. */
export const SHOWN = 8;
function pageCard(card, events, view, today) {
  const pages = pagesOf(events), index = sheetOf(view, pages, events, today), page = pages[index];
  const mine = within(events, page), day = mine.some(e => dayOn(e, page) === view.day) ? view.day : null, wanted = day ? mine.filter(e => dayOn(e, page) === day) : mine;
  const all = view.all === index || wanted.length <= SHOWN + 2, next = Math.max(0, wanted.findIndex(e => e.last >= today)), from = Math.min(next, wanted.length - SHOWN);
  const shown = all ? wanted : wanted.slice(from, from + SHOWN); // what is over steps back first
  const over = events.every(e => e.last < today); // when everything is over, nothing needs to step back
  const start = monday(page.first), grid = { events, bands: bandsOf(events), today, day };
  const weeks = Array.from({ length: Math.round((at(monday(page.last)) - at(start)) / DAY / 7) + 1 }, (_, i) => week(plus(start, i * 7), page, grid));
  const name = nameOf(page, today), sub = [card.title ? name : '', count(mine.length), card.free].filter(Boolean).join(' · ');
  const arrow = (to, icon, label) => `<button type="button" class="blk-cal__turn" data-way="${icon}" aria-label="${label}"${pages[to] ? '' : ' disabled'}>${svg(icon, 14)}</button>`;
  const turner = pages.length < 2 ? '' : `<div class="blk-cal__pager">${arrow(index - 1, 'chevl', page.month ? t('Voriger Monat', 'Previous month') : t('Vorige Woche', 'Previous week'))}<span class="blk-pages__count"><b>${index + 1}</b>/${pages.length}</span>${arrow(index + 1, 'chevr', page.month ? t('Nächster Monat', 'Next month') : t('Nächste Woche', 'Next week'))}</div>`;
  const days = [...new Set(shown.map(e => dayOn(e, page)))];
  return `<div class="blk-card blk-cal blk-cal--${page.month ? 'month' : 'week'}">
    <div class="blk-cal__head"><div><b class="blk-head__title" data-roll="title">${esc(card.title || name)}</b><span class="blk-head__sub" data-roll="sub">${esc(sub)}</span></div>${turner}</div>
    <div class="blk-cal__pages" data-flip="pages" data-flip-height${view.turn ? ` data-flip-turn="${view.turn}"` : ''}><div class="blk-cal__page">
      <div class="blk-cal__grid" role="group" aria-label="${esc(name)}">${page.month ? `<div class="blk-cal__names" aria-hidden="true">${Array.from({ length: 7 }, (_, i) => `<small>${esc(short(plus(start, i)))}</small>`).join('')}</div>` : ''}${weeks.join('')}</div>
      <ul class="blk-list blk-cal__days">${days.map(iso => `<li class="blk-cal__day" aria-label="${esc(LONG.one(iso))}">${leaf(iso, iso === today, `d${iso}`)}<div>${shown.filter(e => dayOn(e, page) === iso).map(e => box(e, `e${index}:${events.indexOf(e)}`, !over && e.last < today, true)).join('')}</div></li>`).join('')}</ul>
      ${all ? '' : `<button type="button" class="blk-more" data-rows="1" data-flip="more">${t(`Alle ${wanted.length} zeigen`, `Show all ${wanted.length}`)} ${svg('chevd', 12)}</button>`}
    </div></div></div>`;
}

function calendar(stored, view = {}) {
  const card = modern(stored), events = eventsOf(card), today = localToday();
  return new Set(events.map(e => e.date)).size > 1 ? pageCard(card, events, view, today) : dayCard(card, events, today);
}
function calendarAct({ card, view, host, d, redraw: draw }) {
  // A longer page at the end of the chat must not open behind the input bar: the chat goes along with it (chat.js).
  const tall = () => host.querySelector('.blk-cal__page')?.offsetHeight || 0;
  const redraw = () => { const before = tall(); draw(); if (tall() > before) window.dispatchEvent(new CustomEvent('orbit:card-foot', { detail: { el: host.querySelector('.blk-cal') } })); };
  const events = eventsOf(modern(card)), pages = pagesOf(events), index = sheetOf(view, pages, events, localToday());
  if (d.day) { view.sheet = index; view.day = view.day === d.day ? null : d.day; return redraw(); }
  if (d.rows) { view.sheet = view.all = index; return redraw(); }
  const to = d.way === 'chevr' ? index + 1 : index - 1;
  if (!d.way || !pages[to]) return;
  Object.assign(view, { sheet: to, day: null, turn: to > index ? 'next' : 'back' });
  redraw();
  view.turn = null;
}

export const DRAW = { calendar };
export const ACT = { calendar: calendarAct };
