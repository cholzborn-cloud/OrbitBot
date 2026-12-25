// What a routine request says about WHEN, for the draft of the form: a repetition only when the words say
// so, a date only when they name exactly one. Whatever the words hint at but cannot be read for sure stays
// open (kind "once", empty date), so it is never guessed into a daily job or "tomorrow".
import { planTime } from './plan-time.js';

const pad = number => String(number).padStart(2, '0');
const dateValue = date => `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;

// Unicode-aware word edges: "\b" sees no edge next to "ü" or "ä".
const words = (source, flags = 'giu') => new RegExp(`(?<![\\p{L}\\p{N}])(?:${source})(?![\\p{L}\\p{N}])`, flags);
const has = (text, source) => words(source, 'iu').test(text);

// Index = Date.getDay().
const DAYS = ['sonntag|sunday', 'montag|monday', 'dienstag|tuesday', 'mittwoch|wednesday', 'donnerstag|thursday', 'freitag|friday', 'samstag|sonnabend|saturday'];
const DAY_ORDER = [1, 2, 3, 4, 5, 6, 0];
const DAY_PART = '(?:morgen|vormittag|mittag|nachmittag|abend|nacht|früh)';
const ANY_DAY = `(?:${DAYS.join('|')})(?:s|${DAY_PART}s?)?`;
const dayNumber = word => DAYS.findIndex(names => new RegExp(`^(?:${names})`, 'i').test(word));

const MONTHS = ['januar|jänner|january|jan', 'februar|february|feb', 'märz|maerz|march|mär|mar', 'april|apr', 'mai|may', 'juni|june|jun', 'juli|july|jul', 'august|aug', 'september|sept|sep', 'oktober|october|okt|oct', 'november|nov', 'dezember|december|dez|dec'];
const MONTH = `(?:${MONTHS.join('|')})`;
const monthNumber = word => MONTHS.findIndex(names => names.split('|').includes(word.toLowerCase()));

const HOLIDAYS = [
  ['silvester|new year[’\']?s eve', 12, 31],
  ['neujahr(?:stag)?|new year[’\']?s day', 1, 1],
  ['heiligabend|christmas eve', 12, 24],
  ['(?:erste[rn]?|1\\.) weihnachts(?:feier)?tag|christmas day', 12, 25],
  ['zweite[rn]? weihnachts(?:feier)?tag|2\\. weihnachts(?:feier)?tag|boxing day', 12, 26],
  ['nikolaus(?:tag)?', 12, 6],
  ['valentinstag|valentine[’\']?s day', 2, 14],
];

const COUNT = { ein: 1, eins: 1, einem: 1, einer: 1, eine: 1, a: 1, an: 1, one: 1, zwei: 2, two: 2, drei: 3, three: 3, vier: 4, four: 4, fünf: 5, five: 5, sechs: 6, six: 6, sieben: 7, seven: 7, acht: 8, eight: 8, neun: 9, nine: 9, zehn: 10, ten: 10, vierzehn: 14, fourteen: 14 };
const NUMBER = `(?:\\d{1,3}|${Object.keys(COUNT).join('|')})`;
const numberOf = word => COUNT[word.toLowerCase()] ?? Number(word);

/** The date of day/month/year, or null when the calendar has no such day. */
const real = (year, month, day) => {
  const date = new Date(year, month - 1, day);
  return date.getFullYear() === year && date.getMonth() === month - 1 && date.getDate() === day ? date : null;
};
/** Without a year: this year, or the next one once the day is over (today still counts). */
function upcoming(month, day, now) {
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  // Eight years ahead covers "29.2.".
  for (let year = now.getFullYear(); year <= now.getFullYear() + 8; year++) {
    const date = real(year, month, day);
    if (date && date >= today) return date;
  }
  return null;
}
const inDays = (now, days) => new Date(now.getFullYear(), now.getMonth(), now.getDate() + days);
function inMonths(now, months) {
  const date = new Date(now.getFullYear(), now.getMonth() + months, now.getDate());
  return date.getDate() === now.getDate() ? date : null; // "in einem Monat" from 31 January names no day
}

/**
 * Every date the words name. A match is cut out of the text, so one mention is never read twice.
 * A date is a Date, or null when words clearly mean a date that cannot be read.
 */
function datesIn(message, now) {
  let text = message;
  const found = [];
  const take = (source, read) => {
    text = text.replace(words(source), (...args) => {
      const date = read(...args);
      if (date === undefined) return args[0]; // not a date after all
      found.push({ date, index: args.at(-2) });
      return '#'.repeat(args[0].length);
    });
  };
  const absolute = (day, month, year) => (year ? real(year.length === 2 ? 2000 + Number(year) : Number(year), month, Number(day)) : upcoming(month, Number(day), now));

  take('(\\d{4})-(\\d{2})-(\\d{2})', (_, y, m, d) => real(Number(y), Number(m), Number(d)));
  take(`(\\d{1,2})(?:\\.|st|nd|rd|th)?\\s*(?:of\\s+)?(${MONTH})\\.?(?:,?\\s+(\\d{4}))?`, (_, d, month, y) => absolute(d, monthNumber(month) + 1, y));
  take(`(${MONTH})\\.?\\s+(?:the\\s+)?(\\d{1,2})(?:st|nd|rd|th)?(?:,?\\s+(\\d{4}))?(?!\\s*(?::\\d|uhr|am|pm))`, (_, month, d, y) => absolute(d, monthNumber(month) + 1, y));
  // "28.12.", "28.12.2027", and "am 28.12"; never "10.10 Uhr" or "Version 2.1".
  take('(?:(am|den|bis|ab|vom|on)\\s+)?(\\d{1,2})\\.\\s?(\\d{1,2})(\\.(?:\\s?(\\d{4}|\\d{2})(?!\\s*(?:uhr|:)))?)?(?!\\s*uhr)', (_, lead, d, m, dot, y) => {
    if ((!lead && !dot) || Number(m) < 1 || Number(m) > 12 || Number(d) < 1 || Number(d) > 31) return undefined;
    return absolute(d, Number(m), y);
  });
  take('(?:am|on)\\s+(\\d{1,2})/(\\d{1,2})(?:/(\\d{4}|\\d{2}))?', (_, a, b, y) => {
    const [first, second] = [Number(a), Number(b)];
    if (first > 12 && second <= 12) return absolute(a, second, y);
    if (second > 12 && first <= 12) return absolute(b, first, y);
    return first === second ? absolute(a, b, y) : null; // "3/4": day or month first?
  });
  for (const [names, month, day] of HOLIDAYS) take(names, () => upcoming(month, day, now));
  take('übermorgen|uebermorgen|(?:the\\s+)?day after tomorrow', () => inDays(now, 2));
  // "Morgen" is also the morning: "am Morgen", "jeden Morgen", "Guten Morgen", "heute Morgen".
  take('(?<!(?:am|heute|jeden|guten|diesen|gestern|den|dem|vom|zum|frühen)\\s+)morgen|tomorrow', () => inDays(now, 1));
  take('heute|today|tonight|this (?:morning|afternoon|evening)', () => inDays(now, 0));
  take(`in\\s+(${NUMBER})\\s+(tage?n?|wochen?|monate?n?|jahr(?:en?)?|days?|weeks?|months?|years?)`, (_, count, unit) => {
    const n = numberOf(count), kind = unit[0].toLowerCase();
    if (/^(tag|day)/i.test(unit)) return inDays(now, n);
    if (kind === 'w') return inDays(now, 7 * n);
    return inMonths(now, /^(j|y)/i.test(unit) ? 12 * n : n);
  });
  take('(?:am|on the)\\s+(\\d{1,2})(?:\\.(?!\\s?\\d)|st|nd|rd|th)(?!\\s*(?:stock|etage|mal|platz|floor|time))', (_, d) => {
    const day = Number(d);
    if (day < 1 || day > 31) return undefined;
    for (let ahead = 0; ahead < 3; ahead++) {
      const date = real(new Date(now.getFullYear(), now.getMonth() + ahead).getFullYear(), ((now.getMonth() + ahead) % 12) + 1, day);
      if (date && date >= inDays(now, 0)) return date;
    }
    return null;
  });

  // Weekdays last: "Freitag, den 8. Januar" only labels the date behind it, and has to fit it.
  const weekday = words(`(?:(next|nächste[nrs]?|naechste[nrs]?|kommende[nrs]?|diese[nrs]?|this|coming)\\s+)?(${ANY_DAY})`);
  for (const match of text.matchAll(weekday)) {
    const day = dayNumber(match[2]), end = match.index + match[0].length;
    const label = /^,?\s*(?:(?:den|der|dem|the)\s+)?(?:am\s+)?(?=#)/i.exec(text.slice(end));
    const labelled = label && found.find(item => item.index === end + label[0].length);
    if (labelled) {
      if (labelled.date && labelled.date.getDay() !== day) labelled.date = null;
      continue;
    }
    const ahead = (day - now.getDay() + 7) % 7;
    const today = /^(diese|this)/i.test(match[1] || '');
    // "am Freitag" said on a Friday: today or in a week? Nobody knows.
    found.push({ date: ahead ? inDays(now, ahead) : today ? inDays(now, 0) : match[1] ? inDays(now, 7) : null, index: match.index });
  }
  return found.map(item => item.date);
}

/** The weekdays of a repetition, or null when the words ask for none. */
function weeklyDays(message) {
  const all = () => [...message.matchAll(words(ANY_DAY))].map(match => dayNumber(match[0]));
  const bare = has(message, `wöchentlich|weekly|jede woche|every week|each week|(?:einmal\\s+(?:pro|in der|die)|once (?:a|per|every))\\s+(?:woche|week)`);
  const days = new Set();
  // "jeden Montag, Mittwoch und Freitag", "every Monday and Thursday"
  const listed = words(`(?:jeden|jede|every|each)\\s+${ANY_DAY}(?:\\s*(?:,|und|and|&|sowie)\\s*(?:(?:jeden|every)\\s+)?${ANY_DAY})*`);
  for (const match of message.matchAll(listed)) for (const day of match[0].matchAll(words(ANY_DAY))) days.add(dayNumber(day[0]));
  const plural = `(?:(?:${DAYS.slice(0, 6).join('|')}|samstag|saturday|sonnabend)s|(?:${DAYS.join('|')})${DAY_PART}s)`;
  if (has(message, plural) || (all().length && (bare || has(message, 'immer|always')))) all().forEach(day => days.add(day));
  return days.size || bare ? DAY_ORDER.filter(day => days.has(day)) : null;
}

// Repetitions the form has no field for. Picking a near one would be a guess.
const UNSUPPORTED = [
  'jährlich|jedes jahr|alle jahre|yearly|annually|every year|each year',
  'stündlich|jede stunde|jede minute|hourly|every hour|every minute',
  `(?:alle|every)\\s+(?!(?:eine?|one)\\s)(?:${NUMBER}|paar|few|couple of)\\s+(?:minuten|stunden|tage|wochen|monate|minutes|hours|days|weeks|months)`,
  `(?:jede[nsr]?|every|each)\\s+(?:\\d+\\.|zweite[nsr]?|dritte[nsr]?|vierte[nsr]?|erste[nsr]?|letzte[nsr]?|other|second|third|first|last|\\d+(?:nd|rd))\\s+(?:${ANY_DAY}|tag|woche|wochenende|monat|day|week|weekend)`,
  `(?:zweimal|dreimal|mehrmals|twice|\\d+\\s*mal|\\d+x|three times)\\s+(?:am|pro|die|in der|im|a|per|every)\\s+(?:tag|woche|monat|jahr|day|week|month|year)`,
  'alle zwei wochen|zweiwöchentlich|vierzehntägig|biweekly|fortnightly|quartalsweise|vierteljährlich|quarterly|halbjährlich',
];

// Words that point to one moment without naming it.
const VAGUE = [
  '(?:nächste|naechste|kommende|diese)[nrs]? (?:woche|monat|jahr)|(?:next|this) (?:week|month|year)',
  '(?:am |nächstes |übers )?wochenende|weekend',
  `(?:im|anfang|mitte|ende|in|next|early|late)\\s+(?:${MONTHS.map(names => names.split('|').slice(0, -1).join('|') || names).join('|')})`,
  '(?:anfang|mitte|ende) (?:der|des|nächste[nr]?) (?:woche|monats|jahres)|monatsende|jahresende|end of (?:the )?(?:week|month|year)',
  'ostern|ostersonntag|ostermontag|pfingsten|easter|thanksgiving|weihnachten|christmas|geburtstag|birthday',
  '(?:am |zum |an )?(?:muttertag|vatertag|karfreitag|feiertag|jahrestag|advent)|mother[’\']?s day|father[’\']?s day|good friday|holiday|anniversary',
  'bald|später|irgendwann|demnächst|soon|later|sometime',
  'einmal|einmalig|once',
];

// The form cannot leave days out, start later or stop: a repetition with such a limit stays open.
const DATEISH = `(?:${ANY_DAY}|${MONTH}|\\d{1,2}\\.|morgen|ende|anfang|nächste[nrms]?|tomorrow|next|the end)`;
const LIMITED = [
  'außer|ausser|ausgenommen|except|but not|nicht (?:am|an|montags|dienstags|mittwochs|donnerstags|freitags|samstags|sonntags)|not on',
  `(?:ab|bis(?: zum)?|starting|from|until|till)\\s+(?:(?:dem|den|on|the)\\s+)?${DATEISH}`,
  `(?:für|for)\\s+(?:${NUMBER}\\s+)(?:tage?n?|wochen?|monate?n?|days?|weeks?|months?)`,
];

/** The day of a monthly job: 1 to 28 as the form offers it, '' when the words name one it cannot keep. */
function monthDay(message) {
  if (has(message, 'letzte[nr]?|last|monatsende|ende|mitte|middle|end')) return '';
  if (has(message, 'erste[nr]?|first|monatsanfang')) return '1';
  const named = /(?<![\p{L}\p{N}:.])(\d{1,2})(?:\.(?!\d)|st|nd|rd|th)/iu.exec(message)?.[1];
  if (!named) return '1';
  return Number(named) >= 1 && Number(named) <= 28 ? String(Number(named)) : '';
}

/** `base` is the form's start choice; the result changes only what the words say. */
export function planSchedule(message, base, now = new Date()) {
  const choice = { ...base, days: [], time: planTime(message) };
  // A time in another zone than the device's cannot be entered as it is.
  if (has(message, 'UTC|GMT|EST|EDT|PST|PDT|CST|CDT|JST')) choice.time = '';
  choice.onceTime = choice.time;
  const repeat = freq => Object.assign(choice, { kind: 'repeat', freq });
  // `unfit`: the words ask for a repetition the form has no field for, so it says that it cannot (routines.js).
  const open = (unfit = false) => Object.assign(choice, { kind: 'once', date: '' }, unfit && { unfit });
  const once = date => Object.assign(choice, { kind: 'once', date: dateValue(date) });

  if (UNSUPPORTED.some(source => has(message, source))) return open(true);
  const workdays = 'montags? bis freitags?|(?:from )?monday (?:to|through|until) friday';
  const rest = message.replace(words(workdays), ' ');
  const repeats = has(message, `täglich|wöchentlich|monatlich|werktags|daily|weekly|monthly|jede[nsr]?|every|each|${DAYS.slice(1, 6).join('s|')}s|samstags|saturdays`);
  if (repeats && LIMITED.some(source => has(rest, source))) return open(true);
  if (has(message, '(?:jedes|every|each) (?:wochenende|weekend)')) {
    // "Werktags um 8 Uhr und jedes Wochenende um 10 Uhr" are two routines.
    if (weeklyDays(message) || has(message, `täglich|daily|werktags|wochentags|an werktagen|weekdays|(?:jeden|every|each) (?:werktag|weekday|tag|day)|${workdays}`)) return open(true);
    return Object.assign(repeat('weekly'), { days: [6, 0] });
  }
  if (has(message, `werktags|wochentags|an werktagen|jeden werktag|weekdays|every weekday|${workdays}`)) return repeat('weekdays');
  const monthly = has(message, 'monatlich|jeden monat|jedes monats|jeden monats|im monat|pro monat|monthly|every month|each month|of the month|(?:once )?(?:a|per) month')
    || has(message, '(?:jeden|every|each)\\s+\\d{1,2}(?:\\.|st|nd|rd|th)');
  if (monthly) {
    const day = monthDay(message);
    return day ? Object.assign(repeat('monthly'), { day }) : open(true);
  }
  const days = weeklyDays(message);
  if (days) return Object.assign(repeat('weekly'), { days });
  if (has(message, 'täglich|jeden (?:tag|morgen|mittag|nachmittag|abend)|jede nacht|am tag|pro tag|daily|nightly|(?:every|each) (?:day|morning|noon|afternoon|evening|night)|(?:once )?(?:a|per) day')) return repeat('daily');

  const offset = words(`in\\s+(${NUMBER}|einer halben)\\s+(minuten?|stunden?|minutes?|hours?)`, 'iu').exec(message);
  if (offset) {
    const half = /halben/i.test(offset[1]), hours = /^(stunde|hour)/i.test(offset[2]);
    const at = new Date(now.getTime() + (half ? 30 : numberOf(offset[1]) * (hours ? 60 : 1)) * 60000);
    choice.time = choice.onceTime = `${pad(at.getHours())}:${pad(at.getMinutes())}`;
    return once(at);
  }

  const dates = datesIn(message, now);
  if (dates.length) {
    const values = new Set(dates.map(date => date && dateValue(date)));
    if (values.size !== 1 || !dates[0]) return open();
    // "Heute um 12 Uhr nachts" is the midnight to come, not the one that is over.
    const tonight = /^00:/.test(choice.onceTime) && dateValue(dates[0]) === dateValue(now);
    return once(tonight ? inDays(now, 1) : dates[0]);
  }
  if (VAGUE.some(source => has(message, source))) return open();
  return choice; // only a time, or nothing: the form's daily default
}
