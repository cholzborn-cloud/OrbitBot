// Opening hours of a place, as OpenStreetMap writes them ("Mo-Fr 08:00-18:00; Sa 10:00-18:00; Su off"): the week as
// a table, and whether it is open now on the clock of the place's own country. Only the common part of the format is
// read; anything else gives null, and the page shows the text as it came.
import { lang, t } from './i18n.js';

const DAYS = ['Mo', 'Tu', 'We', 'Th', 'Fr', 'Sa', 'Su'];
/** Countries with one clock (most of them): a place elsewhere shows its hours without "open now". */
const CLOCKS = {
  DE: 'Europe/Berlin', AT: 'Europe/Vienna', CH: 'Europe/Zurich', LI: 'Europe/Vaduz', LU: 'Europe/Luxembourg', BE: 'Europe/Brussels', NL: 'Europe/Amsterdam',
  FR: 'Europe/Paris', IT: 'Europe/Rome', ES: 'Europe/Madrid', GB: 'Europe/London', IE: 'Europe/Dublin', DK: 'Europe/Copenhagen', SE: 'Europe/Stockholm',
  NO: 'Europe/Oslo', FI: 'Europe/Helsinki', PL: 'Europe/Warsaw', CZ: 'Europe/Prague', SK: 'Europe/Bratislava', HU: 'Europe/Budapest', SI: 'Europe/Ljubljana',
  HR: 'Europe/Zagreb', RS: 'Europe/Belgrade', BA: 'Europe/Sarajevo', ME: 'Europe/Podgorica', MK: 'Europe/Skopje', AL: 'Europe/Tirane', GR: 'Europe/Athens',
  BG: 'Europe/Sofia', RO: 'Europe/Bucharest', EE: 'Europe/Tallinn', LV: 'Europe/Riga', LT: 'Europe/Vilnius', MT: 'Europe/Malta', CY: 'Asia/Nicosia',
  IS: 'Atlantic/Reykjavik', TR: 'Europe/Istanbul', IL: 'Asia/Jerusalem', AE: 'Asia/Dubai', JP: 'Asia/Tokyo', KR: 'Asia/Seoul', CN: 'Asia/Shanghai',
  TH: 'Asia/Bangkok', SG: 'Asia/Singapore', IN: 'Asia/Kolkata', EG: 'Africa/Cairo', MA: 'Africa/Casablanca', ZA: 'Africa/Johannesburg',
};
const TOKEN = /(Mo|Tu|We|Th|Fr|Sa|Su|PH|SH)(?![a-z])|(\d{1,2}:\d{2})\s*[-–]\s*(\d{1,2}:\d{2})\+?|(\d{1,2}:\d{2})\+|(off|closed)|([-–,])|\s+|"[^"]*"/y;
const minutes = text => { const [h, m] = text.split(':').map(Number); return h * 60 + m; };

/** The times of a day in order; those that overlap or touch become one ("10:00-20:00, Fr 10:00-22:00" is open until 22:00). */
function joined(times) {
  const day = [];
  for (const [from, to] of [...times].sort((a, b) => a[0] - b[0])) {
    const last = day.at(-1);
    if (last && from <= last[1]) last[1] = Math.max(last[1], to);
    else day.push([from, to]);
  }
  return day;
}

/** Seven lists (Monday first) of [from, to] in minutes, `to` past midnight above 1440; null when the text is not understood. */
export function weekHours(text) {
  const source = String(text ?? '').trim();
  if (!source) return null;
  if (source === '24/7') return DAYS.map(() => [[0, 1440]]);
  const week = DAYS.map(() => []);
  const told = new Set(); // the days a rule speaks of: with all seven even "off" alone is a week
  let found = false;
  for (const rule of source.split(';').map(r => r.trim()).filter(Boolean)) {
    // Single dates, weeks and "the first Sunday" change some days of the year only: the normal week stays.
    if (/\b(Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec|week|easter|\d{4})\b|\[/.test(rule)) continue;
    let days = null, range = null, times = null;
    const done = new Set(); // the days this rule has set: a comma adds hours to them, only the next rule (after a semicolon) replaces them
    const close = () => {
      if (times) for (const day of new Set(days || DAYS.keys())) {
        week[day] = joined(done.has(day) && times.length ? [...week[day], ...times] : times);
        done.add(day); told.add(day);
      }
      days = range = times = null;
    };
    TOKEN.lastIndex = 0;
    while (TOKEN.lastIndex < rule.length) {
      const token = TOKEN.exec(rule);
      if (!token) return null;
      const [, day, from, to, since, off, mark] = token;
      if (day) {
        if (times) close(); // "Su-Th 08:00-01:00, Fr,Sa 08:00-03:00": the next days begin
        days ||= [];
        const index = DAYS.indexOf(day);
        if (index < 0) { range = null; continue; } // public and school holidays
        if (range != null) { for (let i = (range + 1) % 7; ; i = (i + 1) % 7) { days.push(i); if (i === index) break; } range = null; } else days.push(index);
      } else if (from) {
        const start = minutes(from), end = minutes(to);
        times = [...(times || []), [start, end <= start ? end + 1440 : end]];
        found = true;
      } else if (since) { times = [...(times || []), [minutes(since), 1440]]; found = true; } else if (off) times = [];
      else if ((mark === '-' || mark === '–') && days?.length && !times) range = days.at(-1);
    }
    close();
  }
  return found || told.size === 7 ? week : null;
}

const pad = n => String(n).padStart(2, '0');
/** 480 → "8:00" (German) or "8:00 AM" (English). */
export function clock(value) {
  const total = value % 1440, h = Math.floor(total / 60), m = total % 60;
  if (lang !== 'en') return value === 1440 ? '24:00' : `${h}:${pad(m)}`;
  return `${h % 12 || 12}:${pad(m)} ${h < 12 ? 'AM' : 'PM'}`;
}
const NAMES = () => [t('Montag', 'Monday'), t('Dienstag', 'Tuesday'), t('Mittwoch', 'Wednesday'), t('Donnerstag', 'Thursday'), t('Freitag', 'Friday'), t('Samstag', 'Saturday'), t('Sonntag', 'Sunday')];

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const DATES = new RegExp(`^(${MONTHS.join('|')})\\s+\\d{1,2}(-\\d{1,2})?(\\s*,\\s*((${MONTHS.join('|')})\\s+)?\\d{1,2}(-\\d{1,2})?)*$`);

/** Easter Sunday of a year, as days since 1970. */
function easter(year) {
  const a = year % 19, b = Math.floor(year / 100), c = year % 100;
  const h = (19 * a + b - Math.floor(b / 4) - Math.floor((b - Math.floor((b + 8) / 25) + 1) / 3) + 15) % 30;
  const l = (32 + 2 * (b % 4) + 2 * Math.floor(c / 4) - h - (c % 4)) % 7;
  const n = h + l - 7 * Math.floor((a + 11 * h + 22 * l) / 451) + 114;
  return Date.UTC(year, Math.floor(n / 31) - 1, (n % 31) + 1) / 864e5;
}

/** Whether today is a public holiday at the place: true and false where that is certain, else null. Only Germany's days are known here. */
function holiday(country, { year, month, date, day }) {
  if (country !== 'DE') return null;
  const key = `${date}.${month}`, after = Date.UTC(year, month - 1, date) / 864e5 - easter(year);
  if (['1.1', '1.5', '3.10', '25.12', '26.12'].includes(key) || [-2, 1, 39, 50].includes(after)) return true;
  // Holidays of some states only, among them Repentance Day (a Wednesday).
  const some = ['6.1', '8.3', '15.8', '20.9', '31.10', '1.11'].includes(key) || [0, 49, 60].includes(after) || (month === 11 && day === 2 && date >= 16 && date <= 22);
  return some ? null : false;
}

/** Whether a rule with dates means today: true, false, or null when it may (month ranges and forms not read here). */
function meansToday(head, { month, date }) {
  if (DATES.test(head)) {
    let at = 0;
    return head.split(',').some(part => {
      const [, name, from, to] = part.trim().match(/^(?:([A-Z][a-z]{2})\s+)?(\d+)(?:-(\d+))?$/);
      if (name) at = MONTHS.indexOf(name) + 1;
      return at === month && date >= Number(from) && date <= Number(to ?? from);
    });
  }
  const named = [...head.matchAll(new RegExp(MONTHS.join('|'), 'g'))].map(m => MONTHS.indexOf(m[0]) + 1);
  const [first, last] = [named[0], named.at(-1)];
  const ranged = new RegExp(`-\\s*(${MONTHS.join('|')})`).test(head) && (first <= last ? month >= first && month <= last : month >= first || month <= last);
  return ranged || named.includes(month) ? null : false;
}

/**
 * What the holidays and dates of the source say about today: undefined when the normal week counts,
 * `{ times }` for other times ([] is closed), null when it cannot be said.
 */
function special(hours, country, here, normal) {
  let result;
  for (const rule of String(hours ?? '').split(';').map(r => r.trim())) {
    const dated = new RegExp(`\\b(${MONTHS.join('|')})\\b`).test(rule);
    if (!dated && !/\b(PH|easter)\b/.test(rule)) continue;
    const off = /\b(off|closed)\b/.test(rule);
    const times = off ? [] : weekHours(`Mo ${(rule.match(/\d{1,2}:\d{2}\s*[-–]\s*\d{1,2}:\d{2}\+?/g) || []).join(',')}`)?.[0];
    const applies = dated ? meansToday(rule.replace(/\s*(\boff\b|\bclosed\b|\d{1,2}:\d{2}).*$/, ''), here) : holiday(country, here);
    if (applies === false) continue;
    // Not certain, but closed either way: nothing to doubt.
    if (applies === null && off && !normal.length) continue;
    // Dates with their own times ("Dec 24 10:00-14:00") are read as closed or open like any other day.
    result = applies && times && !/\beaster\b/.test(rule) ? { times } : null;
  }
  return result;
}

/** Day (Monday 0) and minute at the place, or null without a known clock. */
function localTime(country, now) {
  const timeZone = CLOCKS[String(country || '').toUpperCase()];
  if (!timeZone) return null;
  const parts = Object.fromEntries(new Intl.DateTimeFormat('en-GB', { timeZone, weekday: 'short', year: 'numeric', month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }).formatToParts(now).map(p => [p.type, p.value]));
  return {
    year: Number(parts.year), month: Number(parts.month), date: Number(parts.day),
    day: ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'].indexOf(parts.weekday), minute: Number(parts.hour) * 60 + Number(parts.minute),
  };
}

/** The times of a day `at` (`{ year, month, date, day }`) with the holidays and dates of `hours`; null when it cannot be said. */
export function timesOn(week, country, at, hours = '') {
  const other = special(hours, String(country || '').toUpperCase(), at, week[at.day]);
  if (other === undefined) return week[at.day];
  return other ? other.times : null;
}

/**
 * `{ open, text }` for now ("bis 18:00", "öffnet 8:00", "öffnet Montag 8:00"), or null when it cannot be known. `hours` is
 * the source text of `week`: its holidays and dates count for today, for last night and for the next opening; `open: null`
 * when they leave it open either way.
 */
export function openNow(week, country, now = new Date(), hours = '') {
  const here = week && localTime(country, now);
  if (!here) return null;
  const dayAt = i => {
    const d = new Date(Date.UTC(here.year, here.month - 1, here.date + i));
    return { year: d.getUTCFullYear(), month: d.getUTCMonth() + 1, date: d.getUTCDate(), day: (d.getUTCDay() + 6) % 7 };
  };
  const timesAt = i => timesOn(week, country, dayAt(i), hours);
  const today = timesAt(0);
  if (!today) return { open: null, text: '' };
  const other = today !== week[here.day]; // a holiday or a date of the source
  if (!other && week.every(day => day.length === 1 && day[0][0] === 0 && day[0][1] === 1440)) return { open: true, text: t('rund um die Uhr', '24 hours') };
  const runningOf = times => times.find(([a, b]) => a <= here.minute && here.minute < b);
  let running = runningOf(today);
  if (!running) {
    const before = timesAt(-1);
    running = runningOf((before ?? week[(here.day + 6) % 7]).map(([a, b]) => [a - 1440, b - 1440]));
    // Yesterday's hours cannot be said, or its late night runs into a closed day.
    if (running && (!before || (other && !today.length))) return { open: null, text: '' };
  }
  if (running) return { open: true, text: t(`bis ${clock(running[1] + 1440 * (running[1] < 0))}`, `until ${clock(running[1])}`) };
  if (other) return { open: false, text: '' };
  for (let i = 0; i < 8; i++) {
    const times = timesAt(i), { day } = dayAt(i);
    if (!times) break; // a day that cannot be said: no next opening
    const next = times.map(([a]) => a).filter(a => i > 0 || a > here.minute).sort((a, b) => a - b)[0];
    if (next != null) return { open: false, text: i === 0 ? t(`öffnet ${clock(next)}`, `opens ${clock(next)}`) : t(`öffnet ${i === 1 ? 'morgen' : NAMES()[day]} ${clock(next)}`, `opens ${i === 1 ? 'tomorrow' : NAMES()[day]} ${clock(next)}`) };
  }
  return { open: false, text: '' };
}

/**
 * `{ open, text }` for a whole other day (`day` as "2027-01-02"): open at all, and its times ("12:00–22:00"). Null when it cannot be
 * said. No clock is needed: the day is meant where the place is.
 */
export function openOn(week, country, day, hours = '') {
  const [year, month, date] = String(day).split('-').map(Number);
  if (!week || !year) return null;
  const times = timesOn(week, country, { year, month, date, day: (new Date(Date.UTC(year, month - 1, date)).getUTCDay() + 6) % 7 }, hours);
  return times && { open: times.length > 0, text: timesText(times) };
}

const timesText = times => times.map(([a, b]) => (a === 0 && b === 1440 ? t('rund um die Uhr', '24 hours') : `${clock(a)}–${clock(b)}`)).join(', ');
/** The week for a table: `{ name, text, today }` per day. */
export function weekRows(week, country, now = new Date()) {
  const today = localTime(country, now)?.day ?? (now.getDay() + 6) % 7;
  return NAMES().map((name, day) => ({
    name, today: day === today,
    text: timesText(week[day]) || t('Geschlossen', 'Closed'),
  }));
}
