// The draft of a new routine: a date stays a date, a repetition needs words that say so, and what cannot
// be read stays open. "Now" is Thursday, 24 December 2026, 12:00 in the device's zone.
import { describe, expect, it } from 'vitest';
import { planSchedule } from '../../../crates/server/assets/core/plan-schedule.js';

const BASE = { kind: 'repeat', freq: 'daily', time: '08:00', days: [], day: '1', date: '2026-12-25', onceTime: '09:00', custom: false };
const NOW = new Date(2026, 11, 24, 12, 0);

/** "once 2026-12-31 23:00", "daily 08:00", "weekly 1,5 08:00", "monthly 15 09:00"; "once ? 09:00" is left open. */
function read(message, now = NOW) {
  const c = planSchedule(message, BASE, now);
  const what = c.kind === 'once' ? `once ${c.date || '?'}` : c.freq === 'weekly' ? `weekly ${c.days.join(',') || '?'}` : c.freq === 'monthly' ? `monthly ${c.day}` : c.freq;
  return `${what} ${(c.kind === 'once' ? c.onceTime : c.time) || '?'}`;
}

const table = cases => it.each(cases)('%s -> %s', (message, expected) => expect(read(message)).toBe(expected));

describe('a named date happens once', () => {
  table([
    ['Erinnere mich am 31. Dezember um 23 Uhr an das Feuerwerk', 'once 2026-12-31 23:00'],
    ['Erinnere mich einmal am 31. Dezember um 23 Uhr', 'once 2026-12-31 23:00'],
    ['am 28.12. um 18 Uhr', 'once 2026-12-28 18:00'],
    ['am 28.12 um 18 Uhr', 'once 2026-12-28 18:00'],
    ['28.12.2027 um 8 Uhr den Vertrag prüfen', 'once 2027-12-28 08:00'],
    ['am 2027-01-15 um 10 Uhr', 'once 2027-01-15 10:00'],
    ['übermorgen um 9 Uhr', 'once 2026-12-26 09:00'],
    ['Übermorgen um 9 Uhr Blumen gießen', 'once 2026-12-26 09:00'],
    ['morgen um 9 Uhr', 'once 2026-12-25 09:00'],
    ['Morgen früh um 7 Uhr wecken', 'once 2026-12-25 07:00'],
    ['heute um 18 Uhr', 'once 2026-12-24 18:00'],
    ['heute Abend um 8 Uhr', 'once 2026-12-24 20:00'],
    ['Weck mich Silvester um 23:55', 'once 2026-12-31 23:55'],
    ['an Silvester, 31.12., um 22 Uhr', 'once 2026-12-31 22:00'],
    ['Heiligabend um 17 Uhr', 'once 2026-12-24 17:00'],
    ['am Montag um 9 Uhr', 'once 2026-12-28 09:00'],
    ['nächsten Freitag um 9 Uhr', 'once 2026-12-25 09:00'],
    ['Kommenden Dienstag um 9 Uhr', 'once 2026-12-29 09:00'],
    ['Montagmorgen um 9 Uhr', 'once 2026-12-28 09:00'],
    ['nächsten Donnerstag um 9 Uhr', 'once 2026-12-31 09:00'],
    ['diesen Donnerstag um 15 Uhr', 'once 2026-12-24 15:00'],
    ['Montag, den 28. Dezember um 9 Uhr', 'once 2026-12-28 09:00'],
    ['in zwei Wochen um 10 Uhr', 'once 2027-01-07 10:00'],
    ['in 3 Tagen um 10 Uhr', 'once 2026-12-27 10:00'],
    ['in einem Monat um 10 Uhr', 'once 2027-01-24 10:00'],
    ['in 30 Minuten an den Kuchen erinnern', 'once 2026-12-24 12:30'],
    ['in 2 Stunden anrufen', 'once 2026-12-24 14:00'],
    ['am 28. um 18 Uhr', 'once 2026-12-28 18:00'],
    ['Remind me on December 31 at 11 pm', 'once 2026-12-31 23:00'],
    ['on 31 December at 11 pm', 'once 2026-12-31 23:00'],
    ['on the 31st of December at 9 am', 'once 2026-12-31 09:00'],
    ['Dec 28 at 6 pm', 'once 2026-12-28 18:00'],
    ['the day after tomorrow at 9 am', 'once 2026-12-26 09:00'],
    ['tomorrow at 9', 'once 2026-12-25 09:00'],
    ['tonight at 9', 'once 2026-12-24 21:00'],
    ["on New Year's Eve at 11:55 pm", 'once 2026-12-31 23:55'],
    ['next Friday at 9 am', 'once 2026-12-25 09:00'],
    ['on Monday at 9 am', 'once 2026-12-28 09:00'],
    ['in two weeks at 10 am', 'once 2027-01-07 10:00'],
    ['in a week at 10 am', 'once 2026-12-31 10:00'],
    ['on 12/28 at 6 pm', 'once 2026-12-28 18:00'],
  ]);
});

describe('over the turn of the year, and times already past', () => {
  table([
    ['am 2. Januar um 9 Uhr', 'once 2027-01-02 09:00'],
    ['am 2.1. um 9 Uhr', 'once 2027-01-02 09:00'],
    ['January 2 at 9 am', 'once 2027-01-02 09:00'],
    ['an Neujahr um 11 Uhr', 'once 2027-01-01 11:00'],
    ['am 23. Dezember um 9 Uhr', 'once 2027-12-23 09:00'],
    ['am 29. Februar um 9 Uhr', 'once 2028-02-29 09:00'],
    ['am 5. um 9 Uhr', 'once 2027-01-05 09:00'],
    // Today with a passed hour stays today: the form then says the time must be in the future.
    ['heute um 8 Uhr', 'once 2026-12-24 08:00'],
    // A named year that is over stays as named.
    ['am 1.5.2025 um 9 Uhr', 'once 2025-05-01 09:00'],
  ]);
  it('counts from the day it is asked on', () => {
    expect(read('am 31. Dezember um 23 Uhr', new Date(2027, 0, 1, 0, 5))).toBe('once 2027-12-31 23:00');
    expect(read('in 30 Minuten', new Date(2026, 11, 31, 23, 45))).toBe('once 2027-01-01 00:15');
  });
});

describe('only words that say so repeat', () => {
  table([
    ['jeden Montag um 9 Uhr', 'weekly 1 09:00'],
    ['montags um 9 Uhr', 'weekly 1 09:00'],
    ['Montags und freitags um 7:45 meine Termine zusammenfassen.', 'weekly 1,5 07:45'],
    ['jeden Montag, Mittwoch und Freitag um 9 Uhr', 'weekly 1,3,5 09:00'],
    ['immer am Sonntag um 19 Uhr', 'weekly 0 19:00'],
    ['wöchentlich am Dienstag um 9 Uhr', 'weekly 2 09:00'],
    ['wöchentlich um 9 Uhr', 'weekly ? 09:00'],
    ['einmal pro Woche um 9 Uhr', 'weekly ? 09:00'],
    ['freitagabends um 7 Uhr', 'weekly 5 19:00'],
    ['Jeden Freitag um 17 Uhr ein kurzer Wochenrückblick.', 'weekly 5 17:00'],
    ['jeden Freitag die Termine für nächste Woche um 8 Uhr', 'weekly 5 08:00'],
    ['every Monday at 9 am', 'weekly 1 09:00'],
    ['on Mondays and Thursdays at 9 am', 'weekly 1,4 09:00'],
    ['weekly on Saturday at 10 am', 'weekly 6 10:00'],
    ['täglich um 8 Uhr', 'daily 08:00'],
    ['jeden Tag um 21 Uhr lesen', 'daily 21:00'],
    ['Fasse mir jeden Morgen um 7 Uhr meine neuen Mails zusammen.', 'daily 07:00'],
    ['jeden Tag um 8 Uhr den Plan für morgen', 'daily 08:00'],
    ['every day at 7 pm', 'daily 19:00'],
    ['every morning at 7 check tomorrow’s weather', 'daily 07:00'],
    ['once a day at 9 am', 'daily 09:00'],
    // A bare time of day is the form's daily default, on purpose.
    ['um 8 Uhr Mails zusammenfassen', 'daily 08:00'],
    ['am Morgen um 8 Uhr Nachrichten', 'daily 08:00'],
    ['Mails zusammenfassen', 'daily ?'],
    ['werktags um 6 Uhr den Wetterbericht holen', 'weekdays 06:00'],
    ['Montag bis Freitag um 8 Uhr', 'weekdays 08:00'],
    ['every weekday at 8 am', 'weekdays 08:00'],
    ['monatlich um 9 Uhr', 'monthly 1 09:00'],
    ['am 15. jedes Monats um 9 Uhr', 'monthly 15 09:00'],
    ['jeden 3. um 9 Uhr', 'monthly 3 09:00'],
    ['on the 15th of every month at 9 am', 'monthly 15 09:00'],
    ['am ersten eines jeden Monats um 9 Uhr', 'monthly 1 09:00'],
  ]);
});

describe('what cannot be read for sure stays open', () => {
  table([
    ['am letzten Tag des Monats monatlich um 9 Uhr', 'once ? 09:00'],
    ['monatlich am 31. um 9 Uhr', 'once ? 09:00'],
    ['jedes Jahr am 3. Mai um 9 Uhr', 'once ? 09:00'],
    ['every year on May 3 at 9 am', 'once ? 09:00'],
    ['alle zwei Wochen um 9 Uhr', 'once ? 09:00'],
    ['alle 3 Tage um 9 Uhr', 'once ? 09:00'],
    ['every other Friday at 9 am', 'once ? 09:00'],
    ['jeden zweiten Montag um 9 Uhr', 'once ? 09:00'],
    ['jeden ersten Montag im Monat um 9 Uhr', 'once ? 09:00'],
    ['zweimal pro Woche um 9 Uhr', 'once ? 09:00'],
    ['stündlich prüfen', 'once ? ?'],
    ['nächste Woche um 9 Uhr', 'once ? 09:00'],
    ['am Wochenende um 10 Uhr', 'once ? 10:00'],
    ['im Januar um 9 Uhr an die Steuer denken', 'once ? 09:00'],
    ['Ende des Monats um 9 Uhr', 'once ? 09:00'],
    ['an Ostern um 9 Uhr', 'once ? 09:00'],
    ['am Muttertag um 9 Uhr', 'once ? 09:00'],
    ['an Karfreitag um 9 Uhr', 'once ? 09:00'],
    ['on Mother’s Day at 9 am', 'once ? 09:00'],
    ['zum Geburtstag um 9 Uhr gratulieren', 'once ? 09:00'],
    ['später erinnern', 'once ? ?'],
    ['einmal um 9 Uhr', 'once ? 09:00'],
    ['am 31. Februar um 9 Uhr', 'once ? 09:00'],
    ['am Donnerstag um 15 Uhr', 'once ? 15:00'],
    ['am Montag und Dienstag um 9 Uhr', 'once ? 09:00'],
    ['am Freitag an den Termin am 31.12. um 9 Uhr erinnern', 'once ? 09:00'],
    ['Freitag, den 28. Dezember um 9 Uhr', 'once ? 09:00'],
    ['vom 3.5. bis 5.5. um 9 Uhr', 'once ? 09:00'],
    ['on 3/4 at 9 am', 'once ? 09:00'],
    ['täglich außer sonntags um 8 Uhr', 'once ? 08:00'],
    ['every day except Sunday at 8 am', 'once ? 08:00'],
    ['jeden Tag bis Freitag um 8 Uhr', 'once ? 08:00'],
    ['ab dem 1. Januar jeden Montag um 9 Uhr', 'once ? 09:00'],
    ['every day for two weeks at 8 am', 'once ? 08:00'],
    ['am 31.12. um 23 Uhr UTC', 'once 2026-12-31 ?'],
  ]);
});

describe('numbers that are no date', () => {
  table([
    ['täglich um 10.10 Uhr Version 2.1 prüfen', 'daily 10:10'],
    ['täglich um 8.30 Uhr', 'daily 08:30'],
    ['um 8 Uhr 1.5 Liter Wasser trinken', 'daily 08:00'],
    ['um 8 Uhr den 24/7 Dienst prüfen', 'daily 08:00'],
  ]);
});

describe('weekends and repetitions the form cannot show', () => {
  it('reads every weekend as Saturday and Sunday', () => {
    expect(planSchedule('jedes Wochenende um 10 Uhr Tipps', BASE)).toMatchObject({ kind: 'repeat', freq: 'weekly', days: [6, 0], time: '10:00' });
    expect(planSchedule('every weekend at 10 am tips', BASE)).toMatchObject({ kind: 'repeat', freq: 'weekly', days: [6, 0], time: '10:00' });
  });
  it.each(['stündlich Mails prüfen', 'jedes zweite Wochenende um 10 Uhr', 'every other weekend at 10', 'jeden Monat am letzten Freitag um 9 Uhr', 'monatlich am 31. um 9 Uhr', 'jeden Tag außer Sonntag um 8 Uhr'])('says that it does not fit: %s', message => {
    expect(planSchedule(message, BASE)).toMatchObject({ kind: 'once', date: '', unfit: true });
  });
  it.each(['werktags um 8 Uhr und jedes Wochenende um 10 Uhr', 'jedes Wochenende um 10 Uhr und jeden Montag um 8 Uhr'])('does not mix two schedules: %s', message => {
    expect(planSchedule(message, BASE)).toMatchObject({ kind: 'once', date: '', unfit: true });
  });
  it('takes the midnight to come for tonight', () => {
    const now = new Date('2026-12-25T10:00');
    for (const text of ['heute um 12 Uhr nachts Backup', 'heute Nacht um 12 Uhr Backup', 'tonight at 12 backup']) {
      expect(planSchedule(text, BASE, now)).toMatchObject({ kind: 'once', date: '2026-12-26', onceTime: '00:00' });
    }
    expect(planSchedule('heute um 12 Uhr Bericht', BASE, now)).toMatchObject({ kind: 'once', date: '2026-12-25', onceTime: '12:00' });
  });
  it.each(['am Wochenende um 10 Uhr', 'bald', 'täglich um 8 Uhr'])('leaves the hint out: %s', message => {
    expect(planSchedule(message, BASE).unfit).toBeUndefined();
  });
});
