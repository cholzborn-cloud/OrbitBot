// The time of day in a routine request, as "HH:MM" or '' when the words name none (the planner then
// leaves the field blank, so an unclear request never turns into an 8 am job).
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
  if (!meridiem && hour < 12 && EVENING.test(message)) hour += 12;
  return `${pad(hour)}:${spoken ? pad(spoken.minute) : clock[2] || '00'}`;
}
