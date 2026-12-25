import { api, botById, copyButton, currentBot, currentGroup, groupById, nav, onServerEvent, onThisMac, paysSelf, selectChat, stateLoaded, showFailure, store, toast } from './core/app.js';
import { $, composing, confirmDialog, copyText, curve, dropdownHtml, esc, escAddress, fieldLine, germanError, glideHeight, modal, ms, outsideOrigin, pillTabs, reducedMotion, setBusy, watchRows } from './core/ui.js';
import { svg } from './core/icons.js';
import { switchHtml } from './core/cell-switch.js';
import { createCheckboxButtonGroup } from './core/checkbox-button-group.js';
import { t, lang } from './core/i18n.js';
import { mountAll } from './core/orbi.js';
import { planSchedule } from './core/plan-schedule.js';
import { pollText } from './core/mail-poll.js';
import { orbOf } from './orbis.js';
import { checkField, lookedLine, modelField, modelLine, nextField, nextLine } from './routine-options.js';
import { PROGRAM } from './core/model-picker.js';

// Routines. A new one starts in the planner: the Orbi asks what and when, the user answers and
// reviews an editable summary (openRoutineEditor with a draft) before anything is saved. What the
// form cannot express (a mail trigger, a price watch, a vague wish) goes to the Orbi's real chat
// as a draft that carries everything typed so far (routineDraft). Changing a routine uses the same
// form and only writes what changed. The overview (all Orbis) and the Orbi panel share the rows.
// Times are device times (CRON_TZ when the device zone differs from the server's).
const WEEKDAYS_SHORT = lang === 'en' ? ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'] : ['So', 'Mo', 'Di', 'Mi', 'Do', 'Fr', 'Sa'];
const WEEKDAYS_EACH = lang === 'en' ? ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'] : ['Sonntag', 'Montag', 'Dienstag', 'Mittwoch', 'Donnerstag', 'Freitag', 'Samstag'];
const RUN_STATUS = { queued: [t('Wartet', 'Waiting'), 'off'], done: [t('Fertig', 'Done'), 'ok'], error: [t('Hat nicht geklappt', 'Did not work'), 'danger'], stopped: [t('Angehalten', 'Stopped'), 'off'], skipped: [t('Ausgelassen', 'Skipped'), 'off'], quiet: [t('Nichts Neues', 'Nothing new'), 'off'], busy: [t('Ausgelassen: Der letzte Lauf war noch nicht fertig', 'Skipped: the last run had not finished'), 'off'] };
/** `busy` in a group routine means the group was, in a direct chat the routine's own last run. */
const runStatus = (status, routine) => (status === 'busy' && routine.groupId ? t('Ausgelassen: Die Gruppe war beschäftigt', 'Skipped: the group was busy') : RUN_STATUS[status]?.[0]);
const DAY_ORDER = [1, 2, 3, 4, 5, 6, 0];
const MONTHS = lang === 'en' ? ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'] : ['Januar', 'Februar', 'März', 'April', 'Mai', 'Juni', 'Juli', 'August', 'September', 'Oktober', 'November', 'Dezember'];
const cache = new Map();
const lastRun = new Map();
const expanded = new Set();
let panelBotId = null;
const pending = new Map();
const loadFailed = new Set();
let freshId = null; // the routine just created: its row glows for a moment
let overview = null;

const pad = number => String(number).padStart(2, '0');
const hm = (hour, minute) => `${Number(hour)}:${pad(Number(minute))}`;
/** Plain spoken time: "8 Uhr", "8:30 Uhr". */
const timeLabel = (hour, minute) => lang === 'en' ? hm(hour, minute) : Number(minute) ? `${hm(hour, minute)} Uhr` : `${Number(hour)} Uhr`;
/** English ordinal: 1st, 2nd, 3rd, 4th, 11th. */
function ord(number) {
  const n = Number(number), rest = n % 100;
  return `${n}${rest >= 11 && rest <= 13 ? 'th' : { 1: 'st', 2: 'nd', 3: 'rd' }[n % 10] || 'th'}`;
}
/** A day of the month: "3." in German, "3rd" in English. */
const dayLabel = number => (lang === 'en' ? ord(number) : `${number}.`);
/** A short date: "3.11." or "3 Nov". */
const shortDay = d => (lang === 'en' ? d.toLocaleDateString('en-GB', { day: 'numeric', month: 'short' }) : `${d.getDate()}.${d.getMonth() + 1}.`);
const clock = value => { const d = new Date(value); return `${pad(d.getHours())}:${pad(d.getMinutes())}`; }; // a timestamp: "09:05", like in the chat
const deviceZone = () => Intl.DateTimeFormat().resolvedOptions().timeZone;
const serverZone = () => store.get().serverState?.tz?.replace(/^:/, '') || deviceZone();
function scheduleSource(routine) {
  const tagged = /^CRON_TZ=(\S+)\s+([\s\S]+)$/.exec(routine.cron?.trim());
  return { zone: tagged?.[1] || serverZone(), cron: tagged?.[2] || routine.cron };
}

// The next actual occurrence determines the local offset, including weeks when
// two countries switch clocks on different days. Paused schedules use today's offset.
function deviceSchedule(routine) {
  const { cron, zone } = scheduleSource(routine), parsed = parseSchedule(cron);
  if (!parsed || zone === deviceZone()) return parsed;
  const at = new Date(routine.nextRunAt || Date.now());
  let parts;
  try {
    const format = new Intl.DateTimeFormat('en-GB', { timeZone: zone, year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', hourCycle: 'h23' });
    parts = Object.fromEntries(format.formatToParts(at).map(({ type, value }) => [type, Number(value)]));
  } catch { return null; } // a server POSIX TZ not known to this browser
  const local = Date.UTC(at.getFullYear(), at.getMonth(), at.getDate(), at.getHours(), at.getMinutes());
  const remote = Date.UTC(parts.year, parts.month - 1, parts.day, parts.hour, parts.minute);
  const [hour, minute] = parsed.time.split(':').map(Number);
  const minutes = hour * 60 + minute + (local - remote) / 60_000, shift = Math.floor(minutes / 1440);
  parsed.time = `${pad(Math.floor((minutes - shift * 1440) / 60))}:${pad((minutes % 60 + 60) % 60)}`;
  if (shift && parsed.freq === 'monthly') return null; // e.g. the day before the 1st varies by month
  if (shift && (parsed.freq === 'weekly' || parsed.freq === 'weekdays')) {
    parsed.days = (parsed.days || [1, 2, 3, 4, 5]).map(day => (day + shift + 7) % 7);
    parsed.freq = 'weekly';
  }
  return parsed;
}
const dayDiff = (from, to) => Math.round((new Date(to.getFullYear(), to.getMonth(), to.getDate()) - new Date(from.getFullYear(), from.getMonth(), from.getDate())) / 86_400_000);
/** Weekday field like "1", "1,3,5", "1-5" -> Set of 0..6, or null when it has anything else. */
function weekdaySet(text) {
  const days = new Set();
  for (const part of String(text).split(',')) {
    const range = /^([0-7])(?:-([0-7]))?$/.exec(part);
    if (!range) return null;
    const [from, to] = [Number(range[1]), range[2] === undefined ? Number(range[1]) : Number(range[2])];
    if (from > to) return null;
    for (let day = from; day <= to; day++) days.add(day % 7);
  }
  return days;
}

/** The plain choice behind a cron string, or null when it fits none of the four frequencies. */
function parseSchedule(cron) {
  const fields = String(cron || '').trim().split(/\s+/);
  if (fields.length !== 5) return null;
  const [minute, hour, day, month, weekday] = fields;
  if (!/^\d{1,2}$/.test(minute) || !/^\d{1,2}$/.test(hour) || month !== '*' || Number(minute) > 59 || Number(hour) > 23) return null;
  const time = `${pad(hour)}:${pad(minute)}`;
  if (day === '*' && weekday === '*') return { freq: 'daily', time };
  if (day === '*') {
    const days = weekdaySet(weekday);
    if (!days) return null;
    if (DAY_ORDER.filter(value => days.has(value)).join() === '1,2,3,4,5') return { freq: 'weekdays', time };
    return { freq: 'weekly', days: [...days], time };
  }
  if (/^\d{1,2}$/.test(day) && weekday === '*' && Number(day) >= 1 && Number(day) <= 31) return { freq: 'monthly', day: String(Number(day)), time };
  return null;
}

// ---------------------------------------------------------------------------- cron (mirrors crates/server/src/cron.rs)
const CRON_RANGES = [[0, 59], [0, 23], [1, 31], [1, 12], [0, 7]];

/** Returns { sets, fields } or { error }; mirrors crates/server/src/cron.rs. */
function parseCron(expression) {
  const fields = String(expression || '').trim().split(/\s+/).filter(Boolean);
  if (fields.length !== 5) return { error: t('Der Zeitplan ist nicht gültig.', 'The schedule is not valid.') };
  const sets = [];
  for (let index = 0; index < 5; index++) {
    const [low, high] = CRON_RANGES[index];
    const set = new Array(high + 1).fill(false);
    for (const part of fields[index].split(',')) {
      if (!/^(?:\*|\d+(?:-\d+)?)(?:\/\d+)?$/.test(part)) return { error: t('Der Zeitplan ist nicht gültig.', 'The schedule is not valid.') };
      const [range, stepText] = part.split('/');
      const step = stepText === undefined ? 1 : Number(stepText);
      const number = text => (/^\d+$/.test(text) ? Number(text) : NaN);
      let start, end;
      if (range === '*') [start, end] = [low, high];
      else if (range.includes('-')) { const [a, b] = range.split('-'); [start, end] = [number(a), number(b)]; }
      else { start = number(range); end = part.includes('/') ? high : start; }
      if (Number.isNaN(start) || Number.isNaN(end) || !(step >= 1)) return { error: t('Der Zeitplan ist nicht gültig.', 'The schedule is not valid.') };
      if (start < low || end > high || start > end) return { error: t('Der Zeitplan ist nicht gültig.', 'The schedule is not valid.') };
      for (let value = start; value <= end; value += step) set[index === 4 && value === 7 ? 0 : value] = true;
    }
    sets.push(set);
  }
  return { sets, fields };
}

const joinList = items => items.length > 1 ? `${items.slice(0, -1).join(', ')}${t(' und ', ' and ')}${items[items.length - 1]}` : items[0] ?? '';
const WEEKDAYS_LOWER = lang === 'en' ? ['Sundays', 'Mondays', 'Tuesdays', 'Wednesdays', 'Thursdays', 'Fridays', 'Saturdays'] : ['sonntags', 'montags', 'dienstags', 'mittwochs', 'donnerstags', 'freitags', 'samstags'];
/** English needs "on" before a list of weekdays ("on Mondays and Fridays"); German does not. */
const onDays = list => t(list, `on ${list}`);
const capitalize = text => text.charAt(0).toUpperCase() + text.slice(1);
const trueIndexes = set => set.map((on, index) => (on ? index : -1)).filter(index => index >= 0);
const regularStep = values => values.length > 1 && values.every((value, index) => index === 0 || value - values[index - 1] === values[1] - values[0]) ? values[1] - values[0] : 0;

/** Only a complete cycle (00,15,30,45) is "every 15 minutes". Ranges, offsets and lists keep their endpoints. */
function describeTimes(hours, minutes) {
  const step = regularStep(minutes), fullHour = step && !minutes[0] && step * minutes.length === 60;
  if (hours.length * minutes.length <= 4) {
    const times = joinList(hours.flatMap(hour => minutes.map(minute => timeLabel(hour, minute))));
    return t(`um ${times}`, `at ${times}`);
  }
  const interval = step === 1 ? t('jede Minute', 'every minute') : t(`alle ${step} Minuten`, `every ${step} minutes`);
  if (hours.length === 24 && fullHour) return interval;
  if (regularStep(hours) === 1 && hours.length < 24 && (minutes.length === 1 || fullHour)) {
    const first = timeLabel(hours[0], minutes[0]), last = timeLabel(hours.at(-1), minutes.at(-1));
    const rate = fullHour ? interval : t('stündlich', 'hourly');
    return t(`${rate} von ${first} bis ${last}`, `${rate} from ${first} to ${last}`);
  }
  const hourList = joinList(hours.map(pad));
  const when = hours.length === 24 ? t('jede Stunde', 'every hour') : t(`in den Stunden ${hourList}`, `during hours ${hourList}`);
  if (fullHour) return `${when}, ${interval}`;
  const list = joinList(minutes.map(pad));
  if (step && minutes.length > 3) return t(`${when}, ${interval} von Minute ${pad(minutes[0])} bis ${pad(minutes.at(-1))}`, `${when}, ${interval} from minute ${pad(minutes[0])} to ${pad(minutes.at(-1))}`);
  return minutes.length === 1 ? t(`${when} zur Minute ${list}`, `${when} at minute ${list}`) : t(`${when} zu den Minuten ${list}`, `${when} at minutes ${list}`);
}

/** "jeden Montag um 8:00", "montags, mittwochs und freitags um 8:00", "am 1. jedes Monats um 9:00". */
function describeSchedule(schedule) {
  const time = timeLabel(...schedule.time.split(':'));
  if (schedule.freq === 'weekdays') return t(`werktags um ${time}`, `on weekdays at ${time}`);
  if (schedule.freq === 'monthly') return t(`am ${Number(schedule.day)}. jedes Monats um ${time}`, `on the ${ord(schedule.day)} of every month at ${time}`);
  if (schedule.freq === 'weekly') {
    const days = DAY_ORDER.filter(day => schedule.days.includes(day));
    return days.length === 1 ? t(`jeden ${WEEKDAYS_EACH[days[0]]} um ${time}`, `every ${WEEKDAYS_EACH[days[0]]} at ${time}`) : t(`${joinList(days.map(day => WEEKDAYS_LOWER[day]))} um ${time}`, `on ${joinList(days.map(day => WEEKDAYS_LOWER[day]))} at ${time}`);
  }
  return t(`jeden Tag um ${time}`, `every day at ${time}`);
}

/** Reads any stored cron string as a German phrase ("alle 15 Minuten", "montags um 8:00 und 17:00"). */
function describeAny(cron) {
  const simple = parseSchedule(cron);
  if (simple) return describeSchedule({ days: [1], day: '1', ...simple });
  const parsed = parseCron(cron);
  if (parsed.error) return t('zu einer eigenen Zeit', 'at a custom time');
  const [minutes, hours, daysOfMonth, months, weekdays] = parsed.sets.map(trueIndexes);
  const [, , domField, monthField, dowField] = parsed.fields;
  const time = describeTimes(hours, minutes);
  const dayOfMonth = t(`am ${joinList(daysOfMonth.map(day => `${day}.`))} des Monats`, `on the ${joinList(daysOfMonth.map(ord))} of the month`);
  const dayOfWeek = new Set(weekdays.map(day => day % 7));
  const weekdayText = [...DAY_ORDER].filter(day => dayOfWeek.has(day)).join() === '1,2,3,4,5' ? t('werktags', 'on weekdays')
    : [...DAY_ORDER].filter(day => dayOfWeek.has(day)).join() === '6,0' ? t('am Wochenende', 'on weekends') : onDays(joinList(DAY_ORDER.filter(day => dayOfWeek.has(day)).map(day => WEEKDAYS_LOWER[day])));
  const everyDay = t('jeden Tag', 'every day');
  let day = domField === '*' && dowField === '*' ? everyDay : domField === '*' ? weekdayText : dowField === '*' ? dayOfMonth : t(`${dayOfMonth} oder ${weekdayText}`, `${dayOfMonth} or ${weekdayText}`);
  if (day === everyDay && /^(alle|jede|every)/.test(time)) day = '';
  const month = monthField === '*' ? '' : t(`im ${joinList(months.map(value => MONTHS[value - 1]))}`, `in ${joinList(months.map(value => MONTHS[value - 1]))}`);
  return [month, day, time].filter(Boolean).join(' ');
}
/** A routine that waits for a mailbox (only that kind is polled with "Jetzt prüfen"). */
const isMail = routine => routine?.trigger?.kind === 'mail';
/** A routine that only a webhook call starts: no schedule, no trigger. */
const hookOnly = routine => !!routine?.webhook && !routine.cron && !routine.onceAt && !routine.trigger;
/** A one-time routine that already ran (or whose moment passed): it is done, not paused. */
const onceOver = routine => !!routine?.onceAt && !routine.enabled && (!!routine.lastRunAt || routine.onceAt <= Date.now());
/** Where a smart-home button or a shortcut sends its call: this server's outside address and the routine's path.
 * Through the Mac app's tunnel (127.0.0.1:<port>) there is no outside address here, so only the path is given. */
const hookPath = routine => `/hooks/routines/${encodeURIComponent(routine.id)}`;
const hookUrl = routine => `${outsideOrigin() || ''}${hookPath(routine)}`;
/** "Darf kaufen: bis 15,00 € pro Kauf, 45,00 € im Monat, bis 9.1.2027" (ADR 30), or the limits a request waits to be allowed for.
 *  `replacing`: a limit that pays now exists beside the waiting one and keeps paying until "Erlauben". */
export function grantText(grant, { replacing = false } = {}) {
  if (!grant) return '';
  const amount = cents => `${(cents / 100).toFixed(2).replace('.', lang === 'en' ? '.' : ',')} ${!grant.currency || grant.currency === 'EUR' ? '€' : grant.currency}`;
  const limits = [amount(grant.perOrderCents), amount(grant.perMonthCents)];
  if (grant.state === 'pending') {
    return replacing
      ? t(`Neues Limit wartet auf Erlauben: bis ${limits[0]} pro Kauf, ${limits[1]} im Monat. Bis dahin gilt das bisherige.`, `New limit waiting for Allow: up to ${limits[0]} per purchase, ${limits[1]} a month. The current one applies until then.`)
      : t(`Wartet auf Erlauben: bis ${limits[0]} pro Kauf, ${limits[1]} im Monat`, `Waiting for Allow: up to ${limits[0]} per purchase, ${limits[1]} a month`);
  }
  const until = new Date(grant.expiresAt).toLocaleDateString(lang === 'en' ? 'en-GB' : 'de-DE', { day: '2-digit', month: '2-digit', year: 'numeric' });
  return t(`Darf kaufen: bis ${limits[0]} pro Kauf, ${limits[1]} im Monat, bis ${until}`, `May buy: up to ${limits[0]} per purchase, ${limits[1]} a month, until ${until}`);
}
/** A routine's purchase limits for the screen: the one that pays now and the one waiting for "Erlauben", each its own line. */
export const grantLines = (grant, pending) => [
  grant && { state: grant.state, text: grantText(grant) },
  pending && { state: pending.state, text: grantText(pending, { replacing: !!grant }) },
].filter(Boolean);
/** The routine has a limit that pays or one that waits (GET …/routines: `grant` and `pendingGrant`, see docs/api.md). */
const hasGrant = routine => !!(routine?.grant || routine?.pendingGrant);
/** Plain list label: "Jeden Montag um 8 Uhr", "Täglich um 18 Uhr", "Am 3. Dezember um 9 Uhr". */
export function scheduleLabel(routine) {
  if (routine.trigger?.kind === 'watch') return t('Beobachtet alle 6 Stunden', 'Watches every 6 hours');
  if (routine.trigger?.kind === 'mail') {
    const who = routine.trigger.accountEmail || (routine.trigger.toolkit === 'outlook' ? 'Outlook' : 'Gmail');
    const state = { error_auth: [' · Postfach getrennt', ' · mailbox disconnected'], error_quota: [' · pausiert (Limit voll)', ' · paused (limit full)'], error_upstream: [' · Postfach antwortet gerade nicht', ' · mailbox is not answering right now'] }[routine.trigger.status];
    return t(`Bei neuer Mail · ${who}${state?.[0] || ''}`, `On new mail · ${who}${state?.[1] || ''}`);
  }
  if (hookOnly(routine)) return t('Startet per Webhook', 'Starts by webhook');
  if (routine.onceAt) {
    const d = new Date(routine.onceAt), year = d.getFullYear() === new Date().getFullYear() ? '' : ` ${d.getFullYear()}`;
    return t(`Einmal am ${d.getDate()}. ${MONTHS[d.getMonth()]}${year} um ${timeLabel(d.getHours(), d.getMinutes())}`, `Once on ${d.getDate()} ${MONTHS[d.getMonth()]}${year} at ${timeLabel(d.getHours(), d.getMinutes())}`);
  }
  const { cron, zone } = scheduleSource(routine);
  const parsed = deviceSchedule(routine);
  const label = parsed?.freq === 'daily' ? t(`Täglich um ${timeLabel(...parsed.time.split(':'))}`, `Daily at ${timeLabel(...parsed.time.split(':'))}`)
    : parsed ? capitalize(describeSchedule(parsed)) : capitalize(describeAny(cron));
  if (zone === deviceZone()) return label;
  // Keep the original rule explicit: daylight saving may change the local projection.
  const original = `${capitalize(describeAny(cron))} (${zone})`;
  if (parsed) return `${label} ${t('(aktuelle Gerätezeit)', '(current device time)')} · ${original}`;
  return routine.nextRunAt ? `${t('Nächstes Mal', 'Next run')} ${nextRunText(routine.nextRunAt)} ${t('(Gerätezeit)', '(device time)')} · ${original}` : original;
}

/** "heute 9:15", "gestern 18:00", "Mo 8:00", else "3.11.". */
function lastRunText(value, now = new Date()) {
  if (!value) return '';
  const d = new Date(value);
  const days = dayDiff(d, now);
  if (days <= 0) return t(`heute ${clock(d)}`, `today ${clock(d)}`);
  if (days === 1) return t(`gestern ${clock(d)}`, `yesterday ${clock(d)}`);
  if (days < 7) return `${WEEKDAYS_SHORT[d.getDay()]} ${clock(d)}`;
  return shortDay(d);
}

/** "heute um 9 Uhr", "morgen um 8:30 Uhr", "am Montag um 8 Uhr", else "am 3.11. um 8 Uhr". */
function nextRunText(value, now = new Date()) {
  const d = new Date(value), days = dayDiff(now, d), at = timeLabel(d.getHours(), d.getMinutes());
  const date = d.getFullYear() === now.getFullYear() ? shortDay(d) : `${shortDay(d)} ${d.getFullYear()}`;
  return days === 0 ? t(`heute um ${at}`, `today at ${at}`) : days === 1 ? t(`morgen um ${at}`, `tomorrow at ${at}`) : days > 1 && days < 7 ? t(`am ${WEEKDAYS_EACH[d.getDay()]} um ${at}`, `on ${WEEKDAYS_EACH[d.getDay()]} at ${at}`) : t(`am ${date} um ${at}`, `on ${date} at ${at}`);
}

// ---------------------------------------------------------------------------- start a routine in the chat
/** Opens the Orbi's chat (the current one, else the main Orbi) and puts `text` in its composer. */
async function askInChat(botId, text) {
  const bots = store.get().bots;
  if (!bots.length) { toast(t('Lege zuerst einen Orbi an.', 'Create an Orbi first.'), true); return false; }
  const id = botById(botId)?.id || currentBot()?.id || (bots.find(bot => bot.primary) || bots[0]).id;
  if (!await selectChat('bot', id)) return false;
  // On narrow windows the panel floats over the chat: close it so the composer is visible.
  if (nav.get().panel && (document.body.classList.contains('panel-over') || getComputedStyle($('.right')).position === 'fixed')) nav.setPanel(null);
  window.dispatchEvent(new CustomEvent('orbit:compose', { detail: { botId: id, text } }));
  return true;
}


/** The groups an Orbi's routine can be aimed at, and the one a routine is aimed at (a group it left does not count). */
const groupsOf = botId => store.get().groups.filter(group => group.members.includes(botId));
const targetGroup = routine => { const group = routine?.groupId && groupById(routine.groupId); return group?.members.includes(routine.botId) ? group : null; };

/** `options`: what the form already chose under "Mehr" (model, next, report); a group has its own model and hands nothing on. */
function routineDraft(routine, what, when, group, name, options = null) {
  const intro = routine ? t(`Ändere die Routine „${routine.name}“:`, `Change the routine “${routine.name}”:`) : t('Erstelle eine Routine:', 'Create a routine:');
  const lines = [`${intro} ${what}`];
  if (name && name !== routine?.name) lines.push(`Name: ${name}`);
  if (when) lines.push(t(`Wann: ${when}`, `When: ${when}`));
  if (group) lines.push(t(`Ziel: Gruppe ${group.name}`, `Target: Group ${group.name}`));
  else if (routine?.groupId) lines.push(t('Ziel: Einzelchat', 'Target: Direct chat'));
  if (options?.report && options.report !== 'open') lines.push(`${t('Wann meldet sie sich?', 'When does it write to you?')} ${REPORTS.find(([key]) => key === options.report)?.[1] || options.report}`);
  if (!group && options?.model) lines.push(`${t('Modell', 'Model')}: ${[PROGRAM[options.model.harness] || options.model.harness, options.model.model].filter(Boolean).join(', ')}`);
  if (!group) for (const item of options?.next || []) lines.push(t(`Danach macht weiter: ${botById(item.botId)?.name || ''}: ${item.brief}`, `Then continues with: ${botById(item.botId)?.name || ''}: ${item.brief}`));
  return lines.join('\n');
}

function onceStatus(routine) {
  const last = lastRun.get(routine.id);
  const status = last && last.at >= routine.lastRunAt && !['manual', 'webhook'].includes(last.trigger) ? last.status : null;
  if (status === 'skipped' || status === 'busy') return t('Ausgelassen', 'Skipped');
  if (status === 'stopped' || status === 'queued' || status === 'error') return RUN_STATUS[status][0];
  return routine.lastRunAt ? t('Erledigt', 'Done') : t('Abgelaufen', 'Expired');
}

const fetchRoutines = botId => api(`bots/${encodeURIComponent(botId)}/routines`, 'GET', undefined, true);

/** Fresh user API entries for settings. Reject an incomplete list instead of claiming there are no limits.
 * routine: { id, botId, name, enabled, grant, pendingGrant, ... } (pass it to revokeGrant).
 * grant (pays now, state 'active') and pending (waits for "Erlauben", state 'pending'), each null when missing:
 * { id, routineId, state, perOrderCents, perMonthCents, usedThisMonthCents, currency, origins, activeAt, expiresAt,
 * createdAt, revokedAt, text }. Times are epoch ms or null. */
export async function listPurchaseGrants() {
  await stateLoaded; // before the first state the bot list is empty, which is not "no limits"
  const lists = await Promise.all(store.get().bots.map(bot => fetchRoutines(bot.id)));
  return lists.flat().filter(hasGrant).map(routine => ({ routine, grant: routine.grant || null, pending: routine.pendingGrant || null }));
}

// ---------------------------------------------------------------------------- shared routine rows
const byNextRun = (a, b) => Number(b.enabled) - Number(a.enabled) || (a.nextRunAt || Infinity) - (b.nextRunAt || Infinity);

function overviewTime(routine) {
  if (!routine.enabled) return '';
  const at = routine.nextRunAt || routine.onceAt;
  if (at) return t(`Nächster Lauf ${nextRunText(at)}`, `Next run ${nextRunText(at)}`);
  if (routine.trigger || hookOnly(routine)) return scheduleLabel(routine);
  return t('Kein nächster Lauf geplant', 'No next run scheduled');
}

function routineRow(routine, all = false) {
  const open = (all ? overview.expanded : expanded).has(routine.id), last = lastRun.get(routine.id);
  const next = routine.enabled && routine.nextRunAt && !routine.onceAt ? t(`Nächstes Mal ${nextRunText(routine.nextRunAt)}`, `Next run ${nextRunText(routine.nextRunAt)}`) : '';
  // "Jetzt ausführen" and webhook calls leave lastRunAt (the clock's) alone: the newest run of the history counts too.
  const ranAt = Math.max(routine.lastRunAt || 0, last?.at || 0);
  const status = last?.at === ranAt ? runStatus(last.status, routine) : '';
  const ran = ranAt ? [t(`Zuletzt ${lastRunText(ranAt)}`, `Last run ${lastRunText(ranAt)}`), status].filter(Boolean).join(' · ')
    : last === null ? t('Status nicht verfügbar', 'Status unavailable') : t('Noch nicht gelaufen', 'Has not run yet');
  const done = onceOver(routine);
  const group = targetGroup(routine);
  const bot = all && botById(routine.botId);
  const when = all && overviewTime(routine);
  const label = scheduleLabel(routine);
  const schedule = [bot?.name, label !== when && label, group && t(`Gruppe ${group.name}`, `Group ${group.name}`)].filter(Boolean).join(' · ');
  return `<div class="rt-row${open ? ' opened' : ''}${routine.id === freshId ? ' fresh' : ''}" data-routine="${esc(routine.id)}">
    <div class="rt-row-header">
      ${bot ? orbOf(bot, 36) : ''}
      <button type="button" class="rt-row-text" data-expand="${esc(routine.id)}" aria-expanded="${open}"><b>${esc(routine.name)}</b><small>${escAddress(schedule)}</small>${when ? `<span class="rt-next">${svg('clock', 14)}${esc(when)}</span>` : ''}</button>
      ${routine.enabled ? '' : `<span class="rt-pause">${done ? onceStatus(routine) : t('Pausiert', 'Paused')}</span>`}
      ${switchHtml({ selected: !!routine.enabled, ariaLabel: routine.enabled ? t(`${routine.name} pausieren`, `Pause ${routine.name}`) : done ? t(`${routine.name} mit neuem Zeitpunkt wieder einschalten`, `Turn ${routine.name} back on with a new time`) : t(`${routine.name} wieder einschalten`, `Turn ${routine.name} back on`), inputAttrs: { 'data-toggle': routine.id }, className: 'rt-switch', attrs: { title: routine.enabled ? t('Pausieren', 'Pause') : t('Wieder einschalten', 'Turn back on') } })}
      <button type="button" class="expander" data-expand="${esc(routine.id)}" aria-expanded="${open}" aria-label="${esc(routine.name)}: ${t('Details', 'Details')}">${svg('chevr', 16)}</button>
    </div>
    ${open ? `<div class="rt-details">
      <p>${esc(routine.instruction)}</p>
      <small>${esc([!all && next, ran].filter(Boolean).join(' · '))}</small>
      ${routine.model ? `<small>${t('Modell', 'Model')}: ${modelLine(routine)}</small>` : ''}
      ${routine.next?.length ? `<small>${esc(nextLine(routine))}</small>` : ''}
      ${routine.check ? `<small>${t('Schaut vorher nach', 'Looks first')}. ${esc(lookedLine(routine.check))}</small>` : ''}
      ${isMail(routine) ? `<small class="rt-polled">${esc(polledLine(routine))}</small>` : ''}
      ${routine.webhook && routine.webhookKey ? hookHtml(routine) : ''}
      ${grantLines(routine.grant, routine.pendingGrant).map(line => `<small class="rt-grant" data-grant="${esc(line.state)}">${esc(line.text)}</small>`).join('')}
      <div class="rt-actions">
        <button type="button" class="btn small" data-run="${esc(routine.id)}"${justStarted.has(routine.id) ? ' disabled' : ''}>${justStarted.has(routine.id) ? (isMail(routine) ? t('Geprüft', 'Checked') : t('Gestartet', 'Started')) : isMail(routine) ? t('Jetzt prüfen', 'Check now') : t('Jetzt ausführen', 'Run now')}</button>
        <button type="button" class="btn small" data-change="${esc(routine.id)}">${t('Ändern', 'Change')}</button>
        <button type="button" class="btn small" data-history="${esc(routine.id)}">${t('Verlauf', 'History')}</button>
        ${hasGrant(routine) ? `<button type="button" class="btn small danger" data-revoke="${esc(routine.id)}">${t('Widerrufen', 'Revoke')}</button>` : ''}
        <button type="button" class="ghost danger" data-delete="${esc(routine.id)}" title="${t('Löschen', 'Delete')}" aria-label="${t('Löschen', 'Delete')}">${svg('trash', 16)}</button>
      </div>
    </div>` : ''}
  </div>`;
}

/** "Startet per Webhook": the address and the key a button or shortcut needs, each with "Kopieren". The key is shown shortened. */
function hookHtml(routine) {
  const key = routine.webhookKey;
  const copy = (what, label) => `<button type="button" class="btn small" data-copy-hook="${what}" data-id="${esc(routine.id)}" aria-label="${esc(label)}">${t('Kopieren', 'Copy')}</button>`;
  return `<div class="rt-hook">
    <small>${t('Webhook: Ein Aufruf (POST) an diese Adresse mit dem Schlüssel startet die Routine, zum Beispiel von einem Smart-Home-Knopf.', 'Webhook: a call (POST) to this address with the key starts the routine, for example from a smart-home button.')}</small>
    <div class="rt-hook-row"><span>${t('Adresse', 'Address')}</span><code>${esc(hookUrl(routine))}</code>${copy('url', outsideOrigin() ? t('Adresse kopieren', 'Copy address') : t('Pfad kopieren', 'Copy path'))}</div>
    ${outsideOrigin() ? '' : `<small class="rt-hook-local">${onThisMac() ? t('OrbitBot läuft auf diesem Mac. Von außen ist die Adresse nicht erreichbar.', 'OrbitBot runs on this Mac. The address cannot be reached from outside.') : t('Von außen gehört die Internetadresse deines Servers davor, die Domain aus der Einrichtung, zum Beispiel https://deine-domain.de/hooks/… Ohne eigene Domain ist der Server von außen nicht erreichbar.', 'From outside, put your server’s internet address in front, the domain from the setup, for example https://your-domain.com/hooks/… Without a domain of its own the server cannot be reached from outside.')}</small>`}
    <div class="rt-hook-row"><span>${t('Schlüssel', 'Key')}</span><code>${esc(`${key.slice(0, 4)}…${key.slice(-4)}`)}</code>${copy('key', t('Schlüssel kopieren', 'Copy key'))}</div>
    <small>${t('Der Schlüssel gehört in den Kopf des Aufrufs: „Authorization: Bearer “ und dann der Schlüssel.', 'The key goes into the header of the call: “Authorization: Bearer ” followed by the key.')}</small>
  </div>`;
}

/** Redrawing a list keeps the focus on the same control of the same routine. Call the result after the list was drawn. */
function keepRowFocus(root) {
  const focus = document.activeElement, rowId = focus?.closest('[data-routine]')?.dataset.routine;
  const control = root.contains(focus) && rowId && ['[data-toggle]', '.rt-row-text', '.expander', '[data-change]', '[data-history]', '[data-run]', '[data-delete]', '[data-revoke]', '[data-copy-hook="url"]', '[data-copy-hook="curl"]'].find(selector => focus.matches(selector));
  return () => { if (control) root.querySelector(`[data-routine="${CSS.escape(rowId)}"] ${control}`)?.focus({ preventScroll: true }); };
}

/** Draws a list only when it changed. Every step of a working Orbi asks for it: the same rows built anew would take the button
 *  away between press and release, and the click would do nothing. */
function draw(root, html) {
  if (root.childElementCount && root.drawnHtml === html) return false;
  const keep = keepRowFocus(root);
  root.innerHTML = html;
  root.drawnHtml = html;
  keep();
  return true;
}

function renderPanel() {
  const root = $('#rtView');
  const bot = currentBot();
  if (!root || !bot || !nav.get().panel) return;
  const routines = (cache.get(bot.id) || []).filter(routine => routine.botId === bot.id)
    .sort(byNextRun);
  const body = loadFailed.has(bot.id) ? `<p class="rt-empty">${t('Die Routinen konnten nicht geladen werden.', 'The routines could not be loaded.')}</p><div><button class="btn small" type="button" data-retry>${t('Erneut versuchen', 'Try again')}</button></div>`
    : !cache.has(bot.id) ? ''
    : routines.length ? `<div class="rt-list">${routines.map(routine => routineRow(routine)).join('')}</div>`
    : `<p class="rt-empty">${t('Noch keine Routinen. Mit + legst du eine an.', 'No routines yet. Use + to add one.')}</p>`;
  root.dataset.bot = bot.id;
  draw(root, `<div class="rt-section-header"><span>${t('Routinen', 'Routines')}</span><button type="button" class="round rt-new" data-new title="${t('Neue Routine', 'New routine')}" aria-label="${t('Neue Routine', 'New routine')}">${svg('plus', 16)}</button></div>${body}`);
}

async function loadRoutines(botId) {
  if (!botId) return;
  const request = Symbol();
  pending.set(botId, request);
  try {
    const routines = await fetchRoutines(botId);
    if (pending.get(botId) !== request) return;
    const ids = new Set(routines.map(item => item.id));
    for (const old of cache.get(botId) || []) {
      if (!ids.has(old.id)) { lastRun.delete(old.id); expanded.delete(old.id); }
    }
    cache.set(botId, routines);
    loadFailed.delete(botId);
    if (currentBot()?.id === botId) renderPanel();
    await loadLastStatus(routines, botId, request);
  } catch {
    if (pending.get(botId) !== request) return;
    cache.delete(botId);
    loadFailed.add(botId);
    if (currentBot()?.id === botId) renderPanel();
  } finally {
    if (pending.get(botId) === request) pending.delete(botId);
  }
}

// Manual and trigger runs can have no lastRunAt. Limit concurrency, not the number of routines.
async function loadLastStatus(routines, botId, request = null) {
  for (let i = 0; i < routines.length; i += 6) {
    const batch = routines.slice(i, i + 6);
    const runs = await Promise.all(batch.map(routine => api(`routines/${encodeURIComponent(routine.id)}/runs`, 'GET', undefined, true).catch(() => null)));
    if (request && pending.get(botId) !== request) return;
    let changed = false;
    batch.forEach(({ id }, index) => {
      const newest = runs[index] === null ? null : runs[index][0], before = lastRun.get(id);
      if (before?.status !== newest?.status || before?.at !== newest?.at || (before === null) !== (newest === null)) {
        lastRun.set(id, newest);
        changed = true;
      }
    });
    if (changed && currentBot()?.id === botId) renderPanel();
    if (changed && batch.some(item => overview?.expanded.has(item.id))) renderOverview();
  }
}

function syncPanel(force = false) {
  const bot = currentBot();
  const changed = bot?.id !== panelBotId;
  panelBotId = bot?.id || null;
  if (!bot || !nav.get().panel) return;
  renderPanel();
  if (changed || force || (!cache.has(bot.id) && !pending.has(bot.id) && !loadFailed.has(bot.id))) loadRoutines(bot.id);
}

// ---------------------------------------------------------------------------- all Orbis
function renderOverview() {
  if (!overview) return;
  const { root, routines, failed } = overview;
  const warning = failed.length ? `<div class="rt-warning" role="alert">${esc(t(`Nicht geladen: ${joinList(failed)}`, `Could not load: ${joinList(failed)}`))}<button class="btn small" type="button" data-retry>${t('Erneut versuchen', 'Try again')}</button></div>` : '';
  const empty = failed.length ? '' : `<p class="rt-empty">${t('Noch keine Routinen. Beschreibe im Chat, was dein Orbi für dich erledigen soll.', 'No routines yet. Describe in chat what your Orbi should do for you.')}</p>`;
  if (draw(root, warning + (routines.length ? `<div class="rt-list">${routines.map(item => routineRow(item, true)).join('')}</div>` : empty))) mountAll(root);
}

// "heute", "morgen" and "gestern" depend on the date, and a passed next run is stale. Redraw at
// midnight and when the window comes back; reload when a shown next run already lies in the past.
let shownDay = new Date().toDateString(), midnight = null;
function watchClock() {
  const tick = () => {
    const day = new Date().toDateString(), overdue = [...cache.values()].flat().some(item => item.enabled && item.nextRunAt && item.nextRunAt < Date.now());
    if (overdue) { syncPanel(true); refreshOverview(); }
    else if (day !== shownDay) { renderPanel(); renderOverview(); }
    shownDay = day;
    clearTimeout(midnight);
    const next = new Date(); next.setHours(24, 0, 1, 0);
    midnight = setTimeout(tick, next - Date.now());
  };
  document.addEventListener('visibilitychange', () => { if (!document.hidden) tick(); });
  tick();
}

async function refreshOverview() {
  if (!overview) return;
  const view = overview, sequence = ++view.sequence;
  await stateLoaded; // right after a reload the Orbis are not known yet: an empty list is not "no routines"
  if (view !== overview || sequence !== view.sequence) return;
  const bots = store.get().bots;
  const lists = await Promise.allSettled(bots.map(bot => fetchRoutines(bot.id)));
  if (view !== overview || sequence !== view.sequence) return;
  view.failed = [];
  view.routines = lists.flatMap((list, i) => {
    if (list.status === 'fulfilled') return list.value;
    view.failed.push(bots[i].name);
    return [];
  }).sort(byNextRun);
  renderOverview();
}

function openOverview() {
  if (overview) return;
  const dialog = modal({
    title: t('Alle Routinen', 'All routines'), className: 'wide rt-overview',
    body: `<div id="rtAll"><p class="rt-empty" role="status">${t('Routinen werden geladen …', 'Loading routines…')}</p></div>`,
    foot: `${paysSelf() ? '' : `<button type="button" class="btn quiet rt-chat" data-limits>${t('Kauflimits', 'Purchase limits')}</button>`}<button type="button" class="btn primary" data-new>${svg('plus', 16)}${t('Neue Routine', 'New routine')}</button>`,
    onClose: () => { overview = null; },
  });
  overview = { dialog, root: dialog.card.querySelector('#rtAll'), routines: [], failed: [], expanded: new Set(), sequence: 0 };
  refreshOverview();
}

// ---------------------------------------------------------------------------- small dialogs
/** The panel reloads when a routine changes. */
function notifyChanged(botId) {
  // A list requested before this write must never overwrite its result.
  if (pending.has(botId) || !cache.has(botId)) loadRoutines(botId);
  renderPanel();
  window.dispatchEvent(new CustomEvent('orbit:routines-changed', { detail: { source: 'panel' } }));
}

/** The last 20 runs of one routine, read only. */
export async function openRunHistory(routine) {
  if (!routine) return;
  const runs = await api(`routines/${encodeURIComponent(routine.id)}/runs`, 'GET', undefined, true).catch(() => null);
  const rows = !runs ? `<div class="rt-run-row"><small>${t('Der Verlauf konnte nicht geladen werden.', 'The history could not be loaded.')}</small></div>`
    : runs.length ? runs.map(run => {
      const [, dot] = RUN_STATUS[run.status] || [run.status, 'off'];
      const status = runStatus(run.status, routine) || run.status;
      const at = new Date(run.at);
      return `<div class="rt-run-row"><span class="status-dot ${dot}" aria-hidden="true"></span><span class="rt-run-text">${esc(at.toLocaleDateString(lang === 'en' ? 'en-GB' : 'de-DE', { weekday: 'long', day: 'numeric', month: 'long' }))}, ${clock(at)}${run.note ? `<em>${esc(run.note)}</em>` : ''}</span><small>${esc(status)}</small></div>`;
    }).join('') : `<div class="rt-run-row"><small>${t('Noch nicht gelaufen.', 'Has not run yet.')}</small></div>`;
  modal({ title: t(`Verlauf: ${routine.name}`, `History: ${routine.name}`), className: 'medium', body: `<div class="rt-history-list rt-up">${rows}</div>`, foot: `<button class="btn" type="button" data-close>${t('Schließen', 'Close')}</button>` });
}

/** One text for deleting a routine, used by the panel. */
export const routineDeleteTexts = routine => ({ title: t(`Routine „${routine.name}“ löschen?`, `Delete routine “${routine.name}”?`), text: t('Die Routine läuft danach nicht mehr. Das lässt sich nicht rückgängig machen.', "The routine will no longer run. This can't be undone."), confirm: t('Löschen', 'Delete') });

/** What the last "Jetzt prüfen" of a mail routine found and when ({ text, at }), shown in its open card (there are no success pills). */
const polled = new Map();
/** The line in the open card: the result with the time of the check ("Heute 9:15 · Geprüft: keine neue Mail"), so an old one never looks new. */
const polledLine = routine => {
  const last = routine.enabled && polled.get(routine.id);
  return last ? `${capitalize(lastRunText(last.at))} · ${last.text}` : '';
};
/** Screen readers hear the result once, from a live region that no re-render of the card replaces. With "Alle Routinen" open it
 *  sits in that dialog (outside its list): a screen reader hears nothing outside an aria-modal dialog. */
function announce(text) {
  const host = overview?.dialog.card?.isConnected ? overview.dialog.card : document.body;
  let region = host.querySelector(':scope > .rt-announce');
  if (!region) { region = Object.assign(document.createElement('div'), { className: 'rt-announce sr-only' }); region.setAttribute('role', 'status'); host.append(region); }
  region.textContent = '';
  requestAnimationFrame(() => { region.textContent = text; }); // a changed text is announced, also the same text twice
}
/** Routines that were just started: their button says so for two seconds (success pills do not exist). */
const justStarted = new Set();
async function runRoutine(routine) {
  if (!routine || justStarted.has(routine.id)) return;
  justStarted.add(routine.id); renderPanel(); renderOverview();
  try {
    // A mail routine has no run without a mail: "check now" looks into the mailbox.
    const result = await api(`routines/${encodeURIComponent(routine.id)}/${isMail(routine) ? 'mail-poll' : 'run'}`, 'POST', {}, true);
    if (isMail(routine)) {
      const text = pollText(result);
      polled.set(routine.id, { text, at: Date.now() });
      announce(text);
      loadRoutines(routine.botId); refreshOverview();
    }
    await new Promise(resolve => setTimeout(resolve, 2000));
  } catch (error) { toast(germanError(error), true); }
  justStarted.delete(routine.id); renderPanel(); renderOverview();
  loadRoutines(routine.botId); // "Zuletzt heute …" right away, not only after the next reload
}

/** Ends the permission to buy at once; the server checks it again right before every payment. */
export async function revokeGrant(routine) {
  if (!hasGrant(routine)) return false;
  const yes = await confirmDialog({ title: t(`Kaufen für „${routine.name}“ widerrufen?`, `Revoke buying for “${routine.name}”?`), text: t('Die Routine kauft danach nichts mehr selbst. Bei jedem Kauf bekommst du wieder eine Bezahlkarte.', 'The routine will no longer buy by itself. You get a pay card for every purchase again.'), confirm: t('Widerrufen', 'Revoke'), danger: true });
  if (!yes) return false;
  try {
    await api(`routines/${encodeURIComponent(routine.id)}/grant`, 'DELETE', undefined, true);
    cache.delete(routine.botId);
    notifyChanged(routine.botId); toast(t('Kaufen widerrufen', 'Buying revoked'));
    return true;
  } catch (error) { toast(germanError(error), true); return false; }
}

async function deleteRoutine(routine) {
  const yes = await confirmDialog({ ...routineDeleteTexts(routine), danger: true });
  if (!yes) return;
  try {
    await api(`routines/${encodeURIComponent(routine.id)}`, 'DELETE', undefined, true);
    if (cache.has(routine.botId)) cache.set(routine.botId, cache.get(routine.botId).filter(item => item.id !== routine.id));
    expanded.delete(routine.id);
    lastRun.delete(routine.id);
    notifyChanged(routine.botId); toast(t('Routine gelöscht', 'Routine deleted'));
  } catch (error) { toast(germanError(error), true); }
}

// ---------------------------------------------------------------------------- the form (new and change)
const FREQUENCIES = [['daily', t('Täglich', 'Daily')], ['weekdays', t('Werktags (Mo–Fr)', 'Weekdays (Mon–Fri)')], ['weekly', t('Wöchentlich', 'Weekly')], ['monthly', t('Monatlich', 'Monthly')]];
const MONTH_DAYS = Array.from({ length: 28 }, (_, index) => [String(index + 1), dayLabel(index + 1)]);
const dateValue = date => `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
/** A Date from the date and time fields, or null while one of them is empty. */
const atDate = (date, time) => {
  const [year, month, day] = String(date).split('-').map(Number), [hour, minute] = String(time).split(':').map(Number);
  return year && hour !== undefined && !Number.isNaN(hour) ? new Date(year, month - 1, day, hour, minute || 0) : null;
};
/** "morgen um 9 Uhr": today and tomorrow in words, so the preset date is never silent. */
const onceWhen = at => {
  const days = Math.round((new Date(at).setHours(0, 0, 0, 0) - new Date().setHours(0, 0, 0, 0)) / 864e5);
  const clock = timeLabel(at.getHours(), at.getMinutes());
  return days === 0 ? t(`heute um ${clock}`, `today at ${clock}`) : days === 1 ? t(`morgen um ${clock}`, `tomorrow at ${clock}`) : lowerFirst(scheduleLabel({ onceAt: at.getTime() })).replace(/^(einmal|once) /, '');
};
const lowerFirst = text => text.charAt(0).toLowerCase() + text.slice(1);
/** The name when the field stays empty: the first sentence of what should happen ("8. Mai" and "z. B." end none); a long one ends on a whole word and "…". */
export function nameFrom(text, max = 60) {
  const sentence = text.trim().replace(/\s+/g, ' ').split(/(?<=(?<!\d|(?:^|\s)\p{L})[.!?])\s/u)[0].replace(/[.,;:!?]+$/, '').trim();
  if (sentence.length <= max) return capitalize(sentence);
  const cut = sentence.slice(0, max), space = cut.lastIndexOf(' ');
  return `${capitalize(cut.slice(0, space > max / 2 ? space : max).replace(/[\s.,;:!?–-]+$/, ''))}…`;
}

/** The 5-field cron of a repeating choice (the API stores it; users never see it). */
export function cronFor({ freq, time, days = [], day = '1' }) {
  const [hour, minute] = time.split(':').map(Number);
  const when = `${minute} ${hour}`;
  return freq === 'weekdays' ? `${when} * * 1-5` : freq === 'weekly' ? `${when} * * ${[...days].sort((a, b) => a - b).join(',')}` : freq === 'monthly' ? `${when} ${Number(day)} * *` : `${when} * * *`;
}

/** When a run writes into the chat. A routine from before this choice runs as it always did until the user picks one. */
const REPORTS = [['open', t('Der Orbi entscheidet', 'The Orbi decides')], ['always', t('Immer, auch ohne Neuigkeiten', 'Always, even without news')], ['news', t('Nur wenn es etwas Neues gibt', 'Only when there is something new')]];
const reportOf = routine => (routine ? routine.report || '' : 'open');
const reportChoices = routine => (reportOf(routine) ? REPORTS : [['', t('Wie bisher', 'As before')], ...REPORTS]);
/** What the server refuses about the start of a routine is said at "Wann?", everything else above the buttons. */
const START_ERRORS = ['schedule_invalid', 'at_in_past', 'routine_incomplete'];

/** What the form starts with: the routine's own schedule when the form can show it, else a morning default. */
function startChoice(routine) {
  const soon = new Date();
  soon.setDate(soon.getDate() + 1);
  const choice = { kind: 'repeat', freq: 'daily', time: '08:00', days: [], day: '1', date: dateValue(soon), onceTime: '09:00', custom: false };
  if (routine?.onceAt) {
    const at = new Date(routine.onceAt);
    return { ...choice, kind: 'once', date: onceOver(routine) ? choice.date : dateValue(at), onceTime: `${pad(at.getHours())}:${pad(at.getMinutes())}` };
  }
  if (!routine) return choice;
  if (hookOnly(routine)) return { ...choice, custom: true };
  const parsed = deviceSchedule(routine);
  if (!parsed || (parsed.freq === 'monthly' && Number(parsed.day) > 28)) return { ...choice, custom: true };
  return { ...choice, ...parsed };
}

/** `fromGroup`: the group chat the user opened it from (sidebar "Neu", the palette, the panel's +). Then one of its members
 *  asks, and the draft is aimed at the group. The overview "Alle Routinen" is global and passes none. A draft that comes back
 *  ("Zurück") keeps the target and everything else the user chose. */
function openRoutineChat(botId = currentBot()?.id, previous = null, fromGroup = null) {
  const { bots } = store.get();
  const group = !previous && fromGroup;
  const member = group && [botId, bots.find(item => item.primary)?.id, ...group.members].find(id => id && group.members.includes(id) && botById(id));
  if (member) previous = { groupId: group.id };
  const bot = botById(member || botId) || bots.find(item => item.primary) || bots[0];
  if (!bot) { toast(t('Lege zuerst einen Orbi an.', 'Create an Orbi first.'), true); return; }
  const prompt = t('Was soll ich für dich tun und wann?', 'What should I do for you, and when?');
  const example = t('Sag mir werktags um 7 Uhr, wie das Wetter wird. Oder: Schau jeden Morgen auf example.com und sag nur Bescheid, wenn es Neues gibt.', 'Tell me the weather on weekdays at 7 am. Or: check example.com every morning and tell me only when something is new.');
  modal({
    title: t('Neue Routine', 'New routine'), className: 'medium rt-planner', form: true, start: '#rtMessage',
    body: `<div class="rt-question">${orbOf(bot, 36)}<div><b>${esc(bot.name)}</b><p>${prompt}</p></div></div>
      <div class="rt-compose"><textarea id="rtMessage" rows="3" maxlength="10000" aria-label="${prompt}" placeholder="${example}">${esc(previous?.instruction || '')}</textarea>
      <button class="btn primary small" id="rtPreview" type="submit">${t('Entwurf ansehen', 'Review draft')}${svg('send', 15)}</button></div>
      <p class="dialog-hint">${t('Du kannst den Entwurf anpassen, bevor du die Routine anlegst.', 'You can edit the draft before creating the routine.')}</p>`,
    foot: `<button type="button" class="btn quiet rt-chat" data-in-chat title="${esc(t('Für Mail-Routinen, Preisbeobachtungen oder wenn du es lieber besprichst', 'For mail routines, price watches or when you would rather talk it through'))}">${esc(t(`Mit ${bot.name} im Chat klären`, `Talk it through with ${bot.name}`))}</button>`,
    onOpen(layer, dialog) {
      mountAll(layer);
      const message = layer.querySelector('#rtMessage'), preview = layer.querySelector('#rtPreview');
      const update = () => { preview.disabled = !message.value.trim(); };
      update();
      message.addEventListener('input', update);
      message.addEventListener('keydown', event => {
        if (event.key !== 'Enter' || event.shiftKey || composing(event)) return;
        event.preventDefault();
        if (!event.repeat) preview.click();
      });
      // The real chat: the Orbi asks back and sets it up. Everything typed so far travels along.
      layer.querySelector('[data-in-chat]').addEventListener('click', () => {
        const what = message.value.trim(), plan = previous?.manual ? previous.schedule : null;
        const at = plan?.kind === 'once' && atDate(plan.date, plan.onceTime);
        const when = !plan ? '' : at ? t(`einmal ${onceWhen(at)}`, `once ${onceWhen(at)}`) : plan.time ? describeSchedule(plan) : '';
        const zone = deviceZone(), timing = when && zone !== serverZone() ? `${when} (${zone})` : when;
        dialog.close();
        askInChat(bot.id, routineDraft(null, what, timing, groupById(previous?.groupId), previous?.name?.trim(), previous));
      });
      layer.onsubmit = event => {
        event.preventDefault();
        const instruction = message.value.trim();
        if (!instruction) return;
        const schedule = previous?.schedule || planSchedule(instruction, startChoice());
        dialog.close();
        openRoutineEditor(bot.id, null, false, { ...previous, instruction, schedule });
      };
    },
  });
}

/**
 * The ONE form for a new routine and for changing one ("Neue Routine" / "Routine ändern"). An existing routine keeps its Orbi
 * (the API cannot move it); a schedule the form cannot show stays as it is until "Zeitplan ändern" is pressed.
 * A finished one-time routine stays finished unless the user picks a new time, or came from its switch (`rearm`).
 */
export function openRoutineEditor(botId = currentBot()?.id, routine = null, rearm = false, draft = null) {
  const bots = store.get().bots;
  if (!bots.length) { toast(t('Lege zuerst einen Orbi an.', 'Create an Orbi first.'), true); return null; }
  const start = draft?.schedule || startChoice(routine);
  const zone = deviceZone(), differentZone = zone !== serverZone();
  const originalZone = routine?.cron && scheduleSource(routine).zone;
  const owner = botById(routine?.botId || botId) || bots.find(bot => bot.primary) || bots[0];
  const days = new Set(start.days);
  const chosen = routine || (draft?.report ? draft : null); // what "Mehr" starts with
  let busy = false;
  const orbiField = routine
    ? `<div class="fld"><span>Orbi</span><p class="rt-readonly">${esc(owner.name)} <small>${t('(lässt sich bei einer bestehenden Routine nicht ändern)', "(can't be changed for an existing routine)")}</small></p></div>`
    : `<div class="fld"><span>${t('Welcher Orbi?', 'Which Orbi?')}</span>${dropdownHtml({ id: 'rtBot', options: bots.map(bot => [bot.id, bot.name]), value: owner.id, label: t('Welcher Orbi?', 'Which Orbi?') })}</div>`;
  const ctl = modal({
    title: routine ? t('Routine ändern', 'Change routine') : draft ? t('Routine prüfen', 'Review routine') : t('Neue Routine', 'New routine'), form: true, className: `medium rt-form${draft ? ' rt-summary' : ''}`, start: '#rtWhat',
    body: `<div class="dialog-fields">
      <label class="fld" id="rtWhatField"><span>${draft ? t('Deine Nachricht', 'Your message') : t('Was soll passieren?', 'What should happen?')}</span><textarea class="field" id="rtWhat" rows="3" maxlength="10000" placeholder="${t('Fasse mir jeden Morgen meine neuen Mails zusammen.', 'Summarize my new emails for me every morning.')}">${esc(routine?.instruction || draft?.instruction || '')}</textarea><small></small></label>
      <label class="fld"><span>${t('Name (optional)', 'Name (optional)')}</span><input class="field" id="rtName" maxlength="100" autocomplete="off" placeholder="${esc(draft ? nameFrom(draft.instruction) : t('Zum Beispiel: Morgen-Überblick', 'For example: Morning overview'))}" value="${esc(routine?.name || draft?.name || '')}"></label>
      ${routine?.trigger ? `<div class="fld"><span>${t('Auslöser', 'Trigger')}</span><p class="rt-readonly">${escAddress(scheduleLabel(routine))}</p></div>` : ''}
      <div class="fld rt-when" role="group" aria-labelledby="rtWhenLabel"${routine?.trigger ? ' hidden' : ''}>
        <span id="rtWhenLabel">${t('Wann?', 'When?')}${differentZone || (originalZone && originalZone !== zone) ? esc(t(` · Gerätezeit (${zone})`, ` · Device time (${zone})`)) : ''}</span>
        <div id="rtKindHolder"></div>
        <div class="rt-grid" id="rtGrid">
          <label class="fld" data-part="once"><span>${t('Datum', 'Date')}</span><input class="field" type="date" id="rtDate" min="${dateValue(new Date())}" value="${esc(start.date)}"></label>
          <div class="fld" data-part="repeat"><span>${t('Wie oft?', 'How often?')}</span>${dropdownHtml({ id: 'rtFreq', options: FREQUENCIES, value: start.freq, label: t('Wie oft?', 'How often?') })}</div>
          <div class="fld" data-part="monthly"><span>${t('Am Tag', 'On day')}</span>${dropdownHtml({ id: 'rtDay', options: MONTH_DAYS, value: start.day, label: t('Am Tag des Monats', 'Day of the month') })}</div>
          <label class="fld"><span>${t('Uhrzeit', 'Time')}</span><input class="field" type="time" id="rtTime"></label>
        </div>
        <div id="rtDays" data-part="weekly"></div>
        <div class="rt-keep" id="rtKeep" hidden><button type="button" class="btn small" id="rtReset">${t('Zeitplan ändern', 'Change schedule')}</button></div>
        ${start.unfit ? `<p class="rt-warning"><span>${t('So eine Wiederholung kann das Formular nicht. Klär sie im Chat, sonst läuft die Routine nur so, wie du es hier einstellst.', 'The form cannot repeat like that. Talk it through in chat, or the routine only runs as you set it here.')}</span> <button type="button" class="btn small" id="rtUnfit">${t('Im Chat klären', 'Talk it through')}</button></p>` : ''}
        <small class="rt-error" id="rtWhenError" role="alert"></small>
        <p class="rt-sentence" id="rtSentence" aria-live="polite"></p>
      </div>
      <div class="rt-destination">${orbiField}<div class="fld" id="rtTargetField" hidden></div></div>
      <details class="oo-advanced rt-more" id="rtMore"${routine?.check || chosen?.next?.length || chosen?.model || ['always', 'news'].includes(chosen?.report) ? ' open' : ''}><summary>${t('Mehr', 'More')}${svg('chevd', 14)}</summary><div class="dialog-fields">
        ${isMail(routine) ? '' : `<div class="fld" id="rtReportField"><span>${t('Wann meldet sie sich?', 'When does it write to you?')}</span>${dropdownHtml({ id: 'rtReport', options: reportChoices(chosen), value: reportOf(chosen), label: t('Wann meldet sie sich?', 'When does it write to you?') })}</div>`}
        <div id="rtOptions"></div>
      </div></details>
      <small class="rt-error" id="rtSaveError" role="alert"></small>
      ${hasGrant(routine) ? `<small class="rt-warning">${t('Änderungen an Aufgabe, Zeitplan oder Ziel beenden das Kauflimit.', 'Changing the task, schedule or target ends the purchase limit.')}</small>` : ''}
    </div>`,
    foot: `${routine ? '' : `<button type="button" class="rt-chat" id="rtChat">${draft ? t('Zurück', 'Back') : t('Im Chat beschreiben', 'Describe in chat')}</button>`}<button type="button" class="btn quiet" data-close>${t('Abbrechen', 'Cancel')}</button><button type="submit" class="btn primary" id="rtSave">${routine ? t('Speichern', 'Save') : t('Anlegen', 'Create')}</button>`,
    onOpen: (layer, dialog) => {
      const q = selector => layer.querySelector(selector);
      let kind = start.kind, custom = start.custom, touched = false;
      /** "Ändern" on a finished one-time routine only to fix its name or text: it keeps its old moment and stays off. */
      const keepDone = () => onceOver(routine) && !rearm && !touched;
      const lastTime = { once: start.onceTime, repeat: start.time }; // each way keeps its own time
      const kindTabs = pillTabs({ items: [{ value: 'once', label: t('Einmal', 'Once') }, { value: 'repeat', label: t('Regelmäßig', 'Repeating') }], value: kind, label: t('Wann?', 'When?'), onChange: value => glideHeight(dialog.card, () => { kind = value; custom = false; touched = true; q('#rtTime').value = lastTime[kind]; refresh(); }) });
      q('#rtKindHolder').append(kindTabs);
      q('#rtTime').value = lastTime[kind];
      const dayGroup = createCheckboxButtonGroup({
        id: 'rtDays', className: 'rt-days', ariaLabel: t('Wochentage', 'Weekdays'), indicator: false,
        items: DAY_ORDER.map(day => ({ value: String(day), label: WEEKDAYS_SHORT[day], ariaLabel: WEEKDAYS_EACH[day], attrs: { 'data-day': day } })),
        value: [...days].map(String), attrs: { 'data-part': 'weekly' },
        onChange: values => { days.clear(); values.forEach(value => days.add(Number(value))); touched = true; refresh(); },
      });
      q('#rtDays').replaceWith(dayGroup.el);

      /** The summary also names the destination when there is only one possible chat. */
      const showTarget = botId => {
        const groups = routine?.trigger ? [] : groupsOf(botId), label = t('Ziel', 'Target');
        const chat = t(`Chat mit ${botById(botId)?.name}`, `Chat with ${botById(botId)?.name}`);
        const target = targetGroup(routine)?.id || (botId === owner.id && draft?.groupId) || '';
        q('#rtTargetField').hidden = !groups.length && !draft;
        q('#rtTargetField').innerHTML = `<span>${label}</span>${groups.length ? dropdownHtml({ id: 'rtTarget', options: [['', chat], ...groups.map(group => [group.id, t(`Gruppe ${group.name}`, `Group ${group.name}`)])], value: groups.some(group => group.id === target) ? target : '', label }) : `<p class="rt-readonly">${esc(chat)}</p>`}`;
      };
      showTarget(owner.id);
      // A group has one model for everyone, so a routine there has none of its own.
      // There the Orbis agree among themselves, so it hands nothing on either.
      const models = modelField(routine, owner, draft), after = nextField(routine, owner, draft);
      const showOptions = () => { models.el.hidden = after.el.hidden = !!q('#rtTarget')?.value; };
      // With a look before the run only news starts it: there is nothing left to choose.
      const showReport = () => { const field = q('#rtReportField'); if (field) field.hidden = look.on(); };
      const look = checkField(routine, () => showReport());
      q('#rtOptions').replaceWith(look.el, after.el, models.el);
      models.load();
      showOptions();
      showReport();
      layer.addEventListener('change', event => { if (event.target.closest('#rtTarget')) showOptions(); });
      // The browser normalizes CRLF in textareas. Compare to the displayed value
      // so renaming alone cannot invalidate an existing permission to buy.
      const originalInstruction = q('#rtWhat').value.trim();
      const originalTarget = q('#rtTarget')?.value || null;
      q('#rtBot')?.addEventListener('change', () => { showTarget(q('#rtBot').value); models.setBot(q('#rtBot').value); after.setBot(q('#rtBot').value); showOptions(); });

      const choice = () => ({ freq: q('#rtFreq').value, time: q('#rtTime').value, days: [...days], day: q('#rtDay').value });
      // Compare the visible choices. Even a round trip through the fields must preserve
      // the original zone, cron spelling and any seconds in a one-time timestamp.
      const sameRepeat = () => originalZone && !start.custom && cronFor(choice()) === cronFor(start);
      const sameOnce = () => routine?.onceAt && !onceOver(routine) && q('#rtDate').value === start.date && q('#rtTime').value === start.onceTime;
      /** Return the preview and only the schedule fields that need to be written. */
      const read = () => {
        const { freq, time, day } = choice();
        if (routine?.trigger) return { text: scheduleLabel(routine) };
        if (kind === 'repeat' && custom) return { text: hookOnly(routine) ? t('Läuft nur, wenn der Webhook aufgerufen wird.', 'Runs only when the webhook is called.') : scheduleLabel(routine) };
        if (!time) return { error: t('Wähle eine Uhrzeit.', 'Pick a time.') };
        if (kind === 'once') {
          if (keepDone()) {
            const state = onceStatus(routine);
            const past = state === t('Erledigt', 'Done') ? t('Ist schon gelaufen', 'Already ran') : state;
            return { text: t(`${past}. Wähl einen neuen Zeitpunkt, damit sie wieder läuft.`, `${past}. Pick a new time to run it again.`) };
          }
          const at = atDate(q('#rtDate').value, time);
          if (!at) return { error: t('Wähle Datum und Uhrzeit.', 'Pick a date and time.') };
          if (dateValue(at) !== q('#rtDate').value || clock(at) !== time) return { error: t('Diese Uhrzeit gibt es an diesem Tag nicht. Wähle eine andere.', 'This time does not exist on that day. Pick another time.') };
          if (at.getTime() <= Date.now() && !sameOnce()) return { error: t('Der Zeitpunkt muss in der Zukunft liegen.', 'The time must be in the future.') };
          const over = onceOver(routine) ? t('Der alte Zeitpunkt ist vorbei. ', 'The old time has passed. ') : ''; // came from the switch: say why the form opened
          const when = t(`einmal ${onceWhen(at)}`, `once ${onceWhen(at)}`);
          const value = differentZone ? at.toISOString() : `${q('#rtDate').value} ${time}`;
          return { text: `${over}${t(`Läuft ${when}.`, `Runs ${when}.`)}`, when, schedule: sameOnce() ? {} : { at: value } };
        }
        if (freq === 'weekly' && !days.size) return { error: t('Wähle mindestens einen Tag.', 'Pick at least one day.') };
        if (sameRepeat() && originalZone !== zone) return { text: scheduleLabel(routine) };
        const when = describeSchedule({ freq, time, days: [...days], day });
        const cron = `${differentZone ? `CRON_TZ=${zone} ` : ''}${cronFor(choice())}`;
        return { text: t(`Läuft ${when}.`, `Runs ${when}.`), when, schedule: sameRepeat() ? {} : { cron } };
      };
      const refresh = (showError = false) => {
        const once = kind === 'once', frequency = q('#rtFreq').value, kept = kind === 'repeat' && custom;
        layer.querySelectorAll('[data-part]').forEach(part => {
          const name = part.dataset.part;
          part.hidden = kept || (name === 'once' ? !once : name === 'repeat' ? once : name === 'weekly' ? once || frequency !== 'weekly' : once || frequency !== 'monthly');
        });
        q('#rtTime').closest('.fld').hidden = kept;
        q('#rtKeep').hidden = !kept;
        kindTabs.setValue(kind);
        const { text, error } = read();
        q('#rtSentence').textContent = error ? (draft && !showError ? error : '') : text;
        q('#rtWhenError').textContent = showError && error ? error : '';
        return error;
      };
      const whatError = message => { q('#rtWhatField').classList.toggle('error', !!message); fieldLine(q('#rtWhatField')).textContent = message; q('#rtWhat').setAttribute('aria-invalid', String(!!message)); };
      q('#rtWhat').addEventListener('input', () => {
        if (q('#rtWhat').value.trim()) whatError('');
        if (draft) q('#rtName').placeholder = nameFrom(q('#rtWhat').value);
      });
      layer.addEventListener('input', event => { if (event.target === q('#rtTime')) lastTime[kind] = q('#rtTime').value; if (event.target.closest('.rt-when')) { touched = true; refresh(); } });
      layer.addEventListener('change', event => { if (event.target.closest('.rt-when')) { touched = true; refresh(); } });
      q('#rtReset').addEventListener('click', () => { custom = false; refresh(); q('#rtFreq .select__trigger')?.focus(); });
      q('#rtChat')?.addEventListener('click', () => {
        const schedule = { ...choice(), kind, time: lastTime.repeat, onceTime: lastTime.once, date: q('#rtDate').value, unfit: start.unfit };
        const previous = { ...models.patch(), ...after.patch(), report: q('#rtReport')?.value, instruction: q('#rtWhat').value, name: q('#rtName').value, groupId: q('#rtTarget')?.value, schedule: touched || draft?.manual ? schedule : null, manual: touched || draft?.manual };
        const botId = q('#rtBot').value;
        dialog.close();
        openRoutineChat(botId, previous);
      });
      q('#rtUnfit')?.addEventListener('click', () => {
        const what = q('#rtWhat').value.trim(), group = groupById(q('#rtTarget')?.value), name = q('#rtName').value.trim(), botId = q('#rtBot').value;
        const options = { ...models.patch(), ...after.patch(), report: q('#rtReport')?.value };
        dialog.close();
        askInChat(botId, routineDraft(null, what, '', group, name, options));
      });
      refresh();

      layer.onsubmit = async event => {
        event.preventDefault();
        if (busy) return;
        const instruction = q('#rtWhat').value.trim();
        const scheduleError = refresh(true);
        whatError(instruction ? '' : t('Schreib auf, was passieren soll.', 'Write down what should happen.'));
        if (!instruction) { q('#rtWhat').focus(); return; }
        if (scheduleError) { (!q('#rtTime').value ? q('#rtTime') : kind === 'once' ? q('#rtDate') : q('#rtDays button')).focus(); return; }
        q('#rtSaveError').textContent = '';
        if (!q('#rtTarget')?.value && !after.check(() => { q('#rtMore').open = true; })) return;
        const name = q('#rtName').value.trim() || nameFrom(instruction);
        // Only what changed is sent, so a save never overwrites a field that changed elsewhere (finding 19).
        // The server compares values: a really changed task, schedule or target ends a purchase limit
        // (ADR 30); the same value sent again does not.
        const body = { ...read().schedule };
        if (name !== routine?.name) body.name = name;
        if (!routine || instruction !== originalInstruction) body.instruction = instruction;
        if (onceOver(routine) && (body.at || body.cron)) body.enabled = true; // a new time switches a finished one-time routine back on
        const groupId = q('#rtTarget')?.value || null;
        if (groupId !== originalTarget) body.groupId = groupId;
        const report = q('#rtReport')?.value;
        if (report && !look.on() && (!routine || report !== reportOf(routine))) body.report = report;
        if (!groupId) Object.assign(body, models.patch(), after.patch());
        Object.assign(body, look.patch());
        if (!Object.keys(body).length) { dialog.close(false); return; }
        busy = true;
        setBusy(q('#rtSave'));
        try {
          const saved = routine
            ? await api(`routines/${encodeURIComponent(routine.id)}`, 'PATCH', body, true)
            : await api(`bots/${encodeURIComponent(q('#rtBot')?.value || owner.id)}/routines`, 'POST', body, true);
          if (cache.has(saved.botId)) cache.set(saved.botId, [...cache.get(saved.botId).filter(item => item.id !== saved.id), saved]);
          dialog.close(true);
          notifyChanged(saved.botId);
          toast(routine ? t('Routine gespeichert', 'Routine saved') : t('Routine angelegt', 'Routine created'));
          if (!routine && !overview) showNewRoutine(saved);
        } catch (error) {
          busy = false;
          setBusy(q('#rtSave'), false);
          // It may stand far above or below what the user sees right now.
          const line = q(START_ERRORS.includes(error.code) && !routine?.trigger ? '#rtWhenError' : '#rtSaveError');
          showFailure(line, germanError(error));
          line?.scrollIntoView({ block: 'nearest' });
        }
      };
    },
  });
  return ctl;
}

/** After "Neue Routine": show it where it lives (that Orbi's chat, panel on Routinen) and let its row glow briefly. */
async function showNewRoutine(saved) {
  if (currentBot()?.id !== saved.botId) await selectChat('bot', saved.botId);
  if (nav.get().panel !== 'activity') nav.setPanel('activity');
  freshId = saved.id;
  renderPanel();
  $(`#rtView [data-routine="${CSS.escape(saved.id)}"]`)?.scrollIntoView({ block: 'nearest' });
  setTimeout(() => { freshId = null; $(`#rtView [data-routine="${CSS.escape(saved.id)}"]`)?.classList.remove('fresh'); }, 1800);
}

async function toggleRoutine(routine, button) {
  if (!routine) return;
  const id = routine.id;
  // A finished one-time routine has no moment left: switching it on asks for a new one.
  if (onceOver(routine) && !routine.webhook) {
    openRoutineEditor(routine.botId, routine, true);
    return;
  }
  const flip = on => {
    button.checked = on;
    button.closest('.switch')?.toggleAttribute('data-selected', on);
    button.closest('.switch__content')?.toggleAttribute('data-selected', on);
  };
  if (button.dataset.saving) { flip(!routine.enabled); return; } // a second press while the first is saved changes nothing
  flip(!routine.enabled); // the switch moves at once; the server answer only confirms (and a failure moves it back)
  button.dataset.saving = 'true'; // not `disabled`: that would drop the keyboard focus before the list is drawn anew
  try {
    const saved = await api(`routines/${encodeURIComponent(id)}`, 'PATCH', { enabled: !routine.enabled }, true);
    if (cache.has(saved.botId)) cache.set(saved.botId, cache.get(saved.botId).map(item => item.id === id ? saved : item));
    notifyChanged(saved.botId);
  } catch (error) { toast(germanError(error), true); flip(!!routine.enabled); }
  finally { delete button.dataset.saving; }
}

function initRoutines() {
  nav.subscribe((state, previous) => { if (state.panel && state.panel !== previous.panel) syncPanel(true); });
  store.subscribe((state, previous) => {
    if (state.current?.id !== previous.current?.id || state.currentType !== previous.currentType || state.bots !== previous.bots || state.groups !== previous.groups) syncPanel();
  });
  onServerEvent(value => {
    // The overview lists every Orbi: any routine change or finished run may change a row.
    if (overview && (value.type === 'routinesChanged' || (value.type === 'message' && value.message?.role === 'routine') || (value.type === 'groupMessage' && value.message?.routine))) refreshOverview();
    if (!panelBotId || !nav.get().panel) return;
    if ((value.type === 'routinesChanged' || (value.type === 'status' && !value.working)) && value.botId === panelBotId) loadRoutines(panelBotId);
    // A different Orbi can finish the last turn of a group discussion.
    if (value.type === 'group' && value.group?.id && cache.get(panelBotId)?.some(item => item.groupId === value.group.id)) loadRoutines(panelBotId);
    if (value.type === 'groupMessage' && value.message?.routine) loadRoutines(panelBotId);
    if (value.type === 'message' && value.message?.role === 'routine' && value.message.botId === panelBotId) loadRoutines(panelBotId);
  });
  window.addEventListener('orbit:resync', () => {
    // The stream was down: every list may be stale. The shown one stays until its answer is here, so nothing blinks and the focus stays.
    const shown = panelBotId, list = cache.get(shown);
    pending.clear(); cache.clear(); loadFailed.clear(); polled.clear();
    for (const id of [...lastRun.keys()]) if (!list?.some(item => item.id === id)) lastRun.delete(id);
    if (list) cache.set(shown, list);
    syncPanel(true); refreshOverview();
  });
  window.addEventListener('orbit:routines-changed', event => { if (event.detail?.source !== 'panel') syncPanel(true); refreshOverview(); });
  window.addEventListener('orbit:all-routines', event => { event.preventDefault(); openOverview(); });
  watchClock();
  window.addEventListener('orbit:new', event => {
    if (event.detail?.kind !== 'routine') return;
    event.preventDefault();
    openRoutineChat(event.detail?.botId, null, currentGroup());
  });
  document.addEventListener('click', event => {
    const root = event.target.closest('#rtView, .rt-overview');
    if (!root) return;
    const all = root === overview?.dialog.card;
    const hit = selector => event.target.closest(selector);
    const routines = all ? overview.routines : cache.get(panelBotId) || [];
    const find = id => routines.find(routine => routine.id === id);
    if (hit('[data-new]')) { if (all) openRoutineChat(); else openRoutineChat(panelBotId || undefined, null, currentGroup()); }
    else if (all && hit('[data-limits]')) {
      overview.dialog.close();
      window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'security', anchor: 'limits' }, cancelable: true }));
    }
    else if (hit('[data-retry]')) { if (all) refreshOverview(); else loadRoutines(panelBotId); }
    else if (hit('[data-toggle]')) toggleRoutine(find(hit('[data-toggle]').dataset.toggle), hit('[data-toggle]'));
    else if (hit('[data-expand]')) {
      const id = hit('[data-expand]').dataset.expand, open = all ? overview.expanded : expanded;
      if (!open.delete(id)) {
        open.add(id);
        if (all) { const routine = find(id); setTimeout(() => loadLastStatus([routine], routine.botId), ms(220)); } // its answer draws the list anew: after the opening
      }
      const play = watchRows(() => (all ? root : $('#rtView')).querySelector('.rt-list'), '.rt-row, .rt-details', el => `${el.classList[0]}:${el.closest('.rt-row').dataset.routine}`, { height: true });
      if (all) renderOverview(); else renderPanel();
      play();
      const turn = [...(all ? root : $('#rtView')).querySelectorAll('.expander')].find(el => el.dataset.expand === id), angles = ['rotate(0deg)', 'rotate(90deg)'];
      if (!reducedMotion()) turn?.animate({ transform: open.has(id) ? angles : angles.reverse() }, { duration: ms(220), easing: curve('orbit-ease-out') });
    }
    else if (hit('[data-change]')) { const routine = find(hit('[data-change]').dataset.change); if (routine) openRoutineEditor(routine.botId, routine); }
    else if (hit('[data-run]')) runRoutine(find(hit('[data-run]').dataset.run));
    else if (hit('[data-history]')) openRunHistory(find(hit('[data-history]').dataset.history));
    else if (hit('[data-copy-hook]')) {
      const button = hit('[data-copy-hook]'), routine = find(button.dataset.id);
      if (routine) copyText(button.dataset.copyHook === 'key' ? routine.webhookKey : hookUrl(routine)).then(ok => copyButton(button, ok));
    }
    else if (hit('[data-revoke]')) revokeGrant(find(hit('[data-revoke]').dataset.revoke));
    else if (hit('[data-delete]')) deleteRoutine(find(hit('[data-delete]').dataset.delete));
    else return;
    event.preventDefault();
  });
  syncPanel(true);
}

initRoutines();
