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

/** Seven lists (Monday first) of [from, to] in minutes, `to` past midnight above 1440; null when the text is not understood. */
export function weekHours(text) {
  const source = String(text ?? '').trim();
  if (!source) return null;
  if (source === '24/7') return DAYS.map(() => [[0, 1440]]);
  const week = DAYS.map(() => []);
  let found = false;
  for (const rule of source.split(';').map(r => r.trim()).filter(Boolean)) {
    // Single dates, weeks and "the first Sunday" change some days of the year only: the normal week stays.
    if (/\b(Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec|week|easter|\d{4})\b|\[/.test(rule)) continue;
    let days = null, range = null, times = null;
    const close = () => {
      if (times) for (const day of days || DAYS.keys()) week[day] = times;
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
  return found ? week : null;
}

const pad = n => String(n).padStart(2, '0');
/** 480 → "8:00" (German) or "8:00 AM" (English). */
export function clock(value) {
  const total = value % 1440, h = Math.floor(total / 60), m = total % 60;
  if (lang !== 'en') return value === 1440 ? '24:00' : `${h}:${pad(m)}`;
  return `${h % 12 || 12}:${pad(m)} ${h < 12 ? 'AM' : 'PM'}`;
}
const NAMES = () => [t('Montag', 'Monday'), t('Dienstag', 'Tuesday'), t('Mittwoch', 'Wednesday'), t('Donnerstag', 'Thursday'), t('Freitag', 'Friday'), t('Samstag', 'Saturday'), t('Sonntag', 'Sunday')];

/** Day (Monday 0) and minute at the place, or null without a known clock. */
function localTime(country, now) {
  const timeZone = CLOCKS[String(country || '').toUpperCase()];
  if (!timeZone) return null;
  const parts = Object.fromEntries(new Intl.DateTimeFormat('en-GB', { timeZone, weekday: 'short', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }).formatToParts(now).map(p => [p.type, p.value]));
  return { day: ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'].indexOf(parts.weekday), minute: Number(parts.hour) * 60 + Number(parts.minute) };
}

/** `{ open, text }` for now ("bis 18:00", "öffnet 8:00", "öffnet Montag 8:00"), or null when it cannot be known. */
export function openNow(week, country, now = new Date()) {
  const here = week && localTime(country, now);
  if (!here) return null;
  if (week.every(day => day.length === 1 && day[0][0] === 0 && day[0][1] === 1440)) return { open: true, text: t('rund um die Uhr', '24 hours') };
  const running = [...week[here.day].map(([a, b]) => [a, b]), ...week[(here.day + 6) % 7].map(([a, b]) => [a - 1440, b - 1440])]
    .find(([a, b]) => a <= here.minute && here.minute < b);
  if (running) return { open: true, text: t(`bis ${clock(running[1] + 1440 * (running[1] < 0))}`, `until ${clock(running[1])}`) };
  for (let i = 0; i < 8; i++) {
    const day = (here.day + i) % 7;
    const next = week[day].map(([a]) => a).filter(a => i > 0 || a > here.minute).sort((a, b) => a - b)[0];
    if (next != null) return { open: false, text: i === 0 ? t(`öffnet ${clock(next)}`, `opens ${clock(next)}`) : t(`öffnet ${i === 1 ? 'morgen' : NAMES()[day]} ${clock(next)}`, `opens ${i === 1 ? 'tomorrow' : NAMES()[day]} ${clock(next)}`) };
  }
  return { open: false, text: '' };
}

/** The week for a table: `{ name, text, today }` per day. */
export function weekRows(week, country, now = new Date()) {
  const today = localTime(country, now)?.day ?? (now.getDay() + 6) % 7;
  return NAMES().map((name, day) => ({
    name, today: day === today,
    text: week[day].length ? week[day].map(([a, b]) => (a === 0 && b === 1440 ? t('rund um die Uhr', '24 hours') : `${clock(a)}–${clock(b)}`)).join(', ') : t('Geschlossen', 'Closed'),
  }));
}
