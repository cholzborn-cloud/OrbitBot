// The time of day in a routine request, as "HH:MM" or '' when the words name none (the planner then
// leaves the field blank, so an unclear request never turns into an 8 am job).
/** The calendar day before `now`. Not 24 hours earlier: after a clock change that can be two days back. */
export const dayBefore = (now = new Date()) => new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1);

/** Runs `fn` when the calendar day changes while the page stays open: at midnight, and when the page comes back, because
 *  timers stand still while the computer sleeps. */
export function onNewDay(fn) {
  let day = new Date().toDateString(), timer = 0;
  const check = () => {
    const today = new Date().toDateString();
    if (today !== day) { day = today; fn(); }
    clearTimeout(timer);
    const next = new Date();
    next.setHours(24, 0, 1, 0);
    timer = setTimeout(check, next - Date.now());
  };
  document.addEventListener('visibilitychange', () => { if (!document.hidden) check(); });
  check();
}

const pad = number => String(number).padStart(2, '0');

// Spoken times: "halb 8" is 7:30, "viertel nach 8" 8:15, "viertel vor 8" and "dreiviertel 8" 7:45,
// "half past 7" 7:30, "quarter past/to 8".
function spokenTime(message) {
  const said = /\b(halb|viertel nach|viertel vor|dreiviertel|half past|quarter past|quarter to)\s+([1-9]|1[0-2])\b/i.exec(message);
  if (!said) return null;
  const word = said[1].toLowerCase(), named = Number(said[2]);
  if (word === 'halb') return { hour: named - 1, minute: 30 };
  if (word === 'half past') return { hour: named, minute: 30 };
  if (word === 'viertel nach' || word === 'quarter past') return { hour: named, minute: 15 };
  return { hour: named - 1, minute: 45 };
}

// "abends", "am Abend", "heute Abend": the time is in the evening. A bare "Abend" is only what the task is about
// ("die Mails von gestern Abend"), so the noun counts only bound to the time words "am", "heute", "jeden", "diesen", "morgen".
const EVENING = /\b(abends|nachmittags|(?:am|heute|jeden|diesen|morgen)\s+(?:abend|nachmittag)|in the\s+(?:evening|afternoon)|this\s+(?:evening|afternoon)|tonight)\b/i;
// "Jeden Freitagabend", "Sonntagnachmittag um", "every Friday evening": a day with its part counts after "jeden" or right
// beside the time, never as what the task is about ("um 8 Uhr die Mails von Freitagabend", "was am Freitagabend lief").
const DAY = '(?:montag|dienstag|mittwoch|donnerstag|freitag|samstag|sonnabend|sonntag)';
const DAY_EN = '(?:monday|tuesday|wednesday|thursday|friday|saturday|sunday)';
const DAY_EVENING = new RegExp(`\\b(?:jeden\\s+${DAY}(?:abend|nachmittag)|uhr\\s+(?:am|diesen)\\s+${DAY}(?:abend|nachmittag)|${DAY}(?:abend|nachmittag)s?(?=,?\\s+(?:um|gegen|ab|\\d))|(?:every|each)\\s+(?:${DAY_EN}\\s+)?(?:evening|afternoon)|at\\s+[\\d:]+\\s+on\\s+${DAY_EN}\\s+(?:evening|afternoon)|${DAY_EN}\\s+(?:evening|afternoon)s?(?=,?\\s+at\\b))\\b`, 'i');
// "every night at 2" stays 02:00, "jede Nacht um 6 Uhr" 06:00
const lateNight = (message, hour) => (hour >= 6 && /\b(?:every|each)\s+night\b/i.test(message)) || (hour >= 9 && /\bjede\s+nacht\b/i.test(message));
/** "12 Uhr nachts", "nachts um 12", "jede Nacht um 12 Uhr": midnight, not noon. */
const midnight = (message, clock) => /\b(?:jede nacht|heute nacht|(?:every|each) night|tonight)\b/i.test(message)
  || /\bnachts\s+(?:um|gegen|ab)\s+$/i.test(message.slice(0, clock.index)) || /^\s*(?:uhr\s+)?(?:nachts|in der nacht|at night)\b/i.test(message.slice(clock.index + clock[0].length));

/** "08:00" for "um 8 Uhr", "7 pm", "7:45", "8.30 Uhr", "halb 8"; "abends", "am Abend" or "in the evening" moves an hour under 12 to the afternoon. */
export function planTime(message) {
  const spoken = spokenTime(message);
  const clock = spoken ? null : /\b([01]?\d|2[0-3])(?:(?::|\.(?=[0-5]\d\s*uhr\b))([0-5]\d)\b|(?=\s*(?:uhr|am|pm)\b))(?:\s*(am|pm)\b)?/i.exec(message)
    || /\b(?:um|at)\s+([01]?\d|2[0-3])\b/i.exec(message);
  if (!spoken && !clock) return '';
  // After German "um", "am" is "on" ("um 12 am Freitag" is noon on Friday), not a.m.
  const meridiem = clock?.[3] && !(/^am$/i.test(clock[3]) && /\bum\s+$/i.test(message.slice(0, clock.index))) ? clock[3] : '';
  let hour = spoken ? spoken.hour : meridiem ? Number(clock[1]) % 12 + (/pm/i.test(meridiem) ? 12 : 0) : Number(clock[1]);
  // "halb 1" / "viertel vor 1" mean 12:30 / 12:45 at noon, unless the words say night.
  if (spoken && hour === 0 && !/\b(nachts|at night)\b/i.test(message)) hour = 12;
  if (!spoken && !meridiem && hour === 12 && midnight(message, clock)) hour = 0;
  else if (!meridiem && hour < 12 && (EVENING.test(message) || DAY_EVENING.test(message) || lateNight(message, hour))) hour += 12;
  return `${pad(hour)}:${spoken ? pad(spoken.minute) : clock[2] || '00'}`;
}
