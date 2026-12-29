// Everyday blocks: weather and table booking (the data table `grid` lives in blocks-shop.js, the calendar in blocks-calendar.js).
// See core/blocks.js for the rules (CSP, escaping, requests).
import { esc } from './ui.js';
import { lang, t } from './i18n.js';
import { svg } from './icons.js';

// ---------------------------------------------------------------- weather glyphs (Gravity: sun, moon, cloud, umbrella, snowflake)
const WX = {
  sun: svg('sun', 22), moon: svg('moon', 20), cloud: svg('cloud', 22), rain: svg('umbrella', 22), snow: svg('snowflake', 22),
  part: `<span class="blk-wx__part" aria-hidden="true">${svg('sun', 14)}${svg('cloud', 22)}</span>`,
};
const glyph = name => WX[name] || WX.cloud;
/** The server writes the days, hours and the sky in German (weather.rs); a card in English says them in English. */
const WX_EN = {
  Heute: 'Today', Jetzt: 'Now', 'Mo.': 'Mon', 'Di.': 'Tue', 'Mi.': 'Wed', 'Do.': 'Thu', 'Fr.': 'Fri', 'Sa.': 'Sat', 'So.': 'Sun',
  Sonnig: 'Sunny', Klar: 'Clear', 'Überwiegend sonnig': 'Mostly sunny', 'Überwiegend klar': 'Mostly clear', 'Teils bewölkt': 'Partly cloudy', Bewölkt: 'Cloudy',
  Nebel: 'Fog', Windig: 'Windy', Nieselregen: 'Drizzle', Regen: 'Rain', Schauer: 'Showers', Schneeregen: 'Sleet', Schnee: 'Snow', Schneeschauer: 'Snow showers', Hagel: 'Hail', Gewitter: 'Thunderstorm',
};
export const wxWord = word => (lang === 'en' && word ? (Object.hasOwn(WX_EN, word) ? WX_EN[word] : String(word).replace(/^(\d{1,2}) Uhr$/, '$1:00')) : word);
const num = value => Number.isFinite(Number(value)) ? Number(value) : 0;

// ---------------------------------------------------------------- weather: now, by the hour, the next days
// The card's numbers are always °C; the °F/°C switch only changes what is drawn. The unit is one choice for every
// weather card (kept in this browser): the switch of one card redraws every weather card of the chat at once, so
// °C and °F never stand side by side and no card changes its unit later without a tap.
const UNIT_KEY = 'orbit.weatherUnit';
let unitNoStore = 'C'; // the choice when this browser cannot keep it (private mode, storage off)
const savedUnit = () => {
  try { const kept = globalThis.localStorage?.getItem(UNIT_KEY); return kept === 'F' || kept === 'C' ? kept : unitNoStore; } catch { return unitNoStore; }
};
const keepUnit = unit => {
  try { if (globalThis.localStorage) return void globalThis.localStorage.setItem(UNIT_KEY, unit); } catch { /* falls through */ }
  unitNoStore = unit;
};
const inUnit = (value, unit) => (unit === 'F' ? num(value) * 9 / 5 + 32 : num(value));
/** The daily list shows this many days until "Mehr anzeigen" is tapped. */
export const WX_DAYS = 5;
function weather(card, view) {
  const unit = savedUnit(), deg = value => `${esc(Math.round(inUnit(value, unit)))}°`;
  const lo = Math.min(...card.days.map(d => num(d.lo))), hi = Math.max(...card.days.map(d => num(d.hi))), span = hi - lo || 1;
  // The day the user asked for (`focus`, 0 = today) leads the card and is the highlighted row.
  const fi = Number.isInteger(card.focus) && card.focus > 0 && card.focus < card.days.length ? card.focus : 0, fd = card.days[fi];
  const days = card.days.slice(fi), more = days.length > WX_DAYS, open = more && !!view?.wxAll;
  const switcher = `<span class="blk-unit" role="group" aria-label="${t('Einheit', 'Unit')}">${['F', 'C'].map(u => `<button type="button" class="blk-unit__b" data-unit="${u}" aria-pressed="${u === unit}">°${u}</button>`).join('')}</span>`;
  const source = card.source || (card.at ? t('Wetterdienst', 'Weather service') : '');
  return `<div class="blk-card blk-wx">
    <div class="blk-wx__main"><span class="blk-wx__big"><b>${deg(fi ? fd.hi : card.temp)}</b></span><span class="blk-wx__desc"><b>${esc(card.city)}</b><span class="blk-wx__line">${esc(wxWord(fi ? fd.day : card.cond))} · <span class="blk-sub">${t('H', 'H')}:${deg(fi ? fd.hi : card.hi)} ${t('T', 'L')}:${deg(fi ? fd.lo : card.lo)}</span></span></span>${switcher}</div>
    ${fi ? '' : `<div class="blk-wx__part-block"><div class="blk-wx__hours" role="group" aria-label="${t('Stündliche Vorhersage', 'Hourly forecast')}">${card.hours.map(([time, icon, d]) => `<span><span class="blk-sub">${esc(wxWord(time))}</span>${glyph(icon)}<b>${deg(d)}</b></span>`).join('')}</div></div>`}
    <div class="blk-wx__part-block"><ul class="blk-wx__days" aria-label="${t('Tägliche Vorhersage', 'Daily forecast')}">${(open ? days : days.slice(0, WX_DAYS)).map((d, i) => `<li${i === 0 ? ' class="is-today"' : ''}><span>${esc(wxWord(d.day))}</span><span class="blk-wx__ico">${glyph(d.icon)}${d.pct ? `<small>${esc(d.pct)} %</small>` : ''}</span><span class="blk-sub">${deg(d.lo)}</span><span class="blk-bar"><i data-l="${((num(d.lo) - lo) / span) * 100}" data-r="${100 - ((num(d.hi) - lo) / span) * 100}"></i></span><span>${deg(d.hi)}</span></li>`).join('')}</ul>
    ${more ? `<button type="button" class="blk-more blk-wx__more" data-wxmore="1" aria-expanded="${open}">${open ? t('Weniger anzeigen', 'Show less') : t('Mehr anzeigen', 'Show more')} ${svg(open ? 'chevu' : 'chevd', 12)}</button>` : ''}</div>
    ${source ? `<div class="blk-foot blk-wx__foot"><span class="blk-sub">${esc(source)}</span></div>` : ''}</div>`; // the licence of the data asks for the source
}
function weatherAct({ view, d, redraw, redrawAll }) {
  if (d?.unit === 'C' || d?.unit === 'F') { keepUnit(d.unit); return (redrawAll || redraw)(); }
  if (d?.wxmore) { view.wxAll = !view.wxAll; return redraw(); }
}

// ---------------------------------------------------------------- table booking: place, when, how many, a wish. The card itself is the summary, so its button sends at once.
const peopleOf = (card, view) => Math.max(1, Math.min(99, Number(view?.people ?? card.people) || 1));
const CLOCK = '\\d{1,2}(?::\\d{2}(?:\\s*(?:Uhr|[ap]\\.?m\\.?))?|\\.\\d{2}\\s*Uhr|\\s*Uhr)';
const WHEN = new RegExp(`^(.*?)(?:\\s*[·,]\\s*|\\s+(?:um|at)\\s+|\\s+)(${CLOCK}(?:\\s*(?:[–-]|bis|to)\\s*${CLOCK})?)$`, 'i');
/** "Mi., 9. Dez. · 19:00" as day and time; any other text stays whole. */
export const whenOf = when => { const m = WHEN.exec(String(when).trim()); return m?.[1] ? { day: m[1], time: m[2] } : { day: String(when), time: '' }; };
function table(card, view, id) {
  const people = peopleOf(card, view), { day, time } = whenOf(card.when);
  return `<div class="blk-card blk-res"><div class="blk-who"><span class="blk-who__icon">${svg('calendar', 18)}</span><div><b>${esc(card.place)}</b><span class="blk-sub">${esc(day)}</span></div>${time ? `<b class="blk-res__time">${esc(time)}</b>` : ''}</div>
    <label class="blk-ask__wish">${svg('pencil', 14)}<input class="blk-note__in" type="text"${id == null ? '' : ` data-keep="note:${esc(id)}"`} placeholder="${esc(card.hint || t('Wunsch, z. B. Fensterplatz', 'Request, e.g. a window seat'))}" aria-label="${t('Wunsch', 'Request')}" value="${esc(view.note ?? card.note ?? '')}" maxlength="160"></label>
    <div class="blk-res__foot"><div class="blk-people"><span>${t('Personen', 'People')}</span><span class="blk-qty blk-qty--big"><button type="button" class="blk-qty__b" data-people="-1" aria-label="${t('Weniger Personen', 'Fewer people')}"${people <= 1 ? ' disabled' : ''}>${svg('minus', 14)}</button><output data-roll="people" aria-live="polite">${people}</output><button type="button" class="blk-qty__b" data-people="1" aria-label="${t('Mehr Personen', 'More people')}">${svg('plus', 14)}</button></span></div>
    <button type="button" class="btn primary" data-reserve="1">${t('Tisch anfragen', 'Request a table')}</button></div></div>`;
}
function tableAct({ card, view, host, d, send, redraw }) {
  if (d?.people) { view.people = peopleOf(card, { people: peopleOf(card, view) + Number(d.people) }); return redraw(); }
  if (!d?.reserve) return;
  const note = (view?.note ?? host.querySelector('.blk-note__in')?.value ?? '').trim(), people = peopleOf(card, view);
  send(t(`Reservier einen Tisch für ${people} im ${card.place}, ${card.when}${note ? `. Wunsch: ${note}` : ''}`, `Reserve a table for ${people} at ${card.place}, ${card.when}${note ? `. Request: ${note}` : ''}`));
}

export const DRAW = { weather, table };
export const ACT = { table: tableAct, weather: weatherAct };
