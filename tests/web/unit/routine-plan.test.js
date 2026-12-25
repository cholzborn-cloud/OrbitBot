// The routine planner reads the time and days from the user's own words.
import { describe, expect, it } from 'vitest';
import { planTime } from '../../../crates/server/assets/core/plan-time.js';

const timeOf = planTime;

describe('routine planner times', () => {
  it('reads clock times as before', () => {
    expect(timeOf('werktags um 8 Uhr Mails')).toBe('08:00');
    expect(timeOf('jeden Tag um 7:45')).toBe('07:45');
    expect(timeOf('every day at 7 pm')).toBe('19:00');
    expect(timeOf('Mails zusammenfassen')).toBe('');
  });

  it('reads spoken German and English times', () => {
    expect(timeOf('jeden montag um halb 8 wetter checken')).toBe('07:30');
    expect(timeOf('täglich viertel nach 9')).toBe('09:15');
    expect(timeOf('täglich viertel vor 9')).toBe('08:45');
    expect(timeOf('täglich dreiviertel 9')).toBe('08:45');
    expect(timeOf('every day at half past 6')).toBe('06:30');
    expect(timeOf('every day at quarter to 7')).toBe('06:45');
  });

  it('reads "halb 1" as noon unless it says night', () => {
    expect(timeOf('täglich halb 1 Mittagessen bestellen')).toBe('12:30');
    expect(timeOf('täglich viertel vor 1')).toBe('12:45');
    expect(timeOf('nachts halb 1 Backup')).toBe('00:30');
  });

  it('moves an evening hour to the afternoon', () => {
    expect(timeOf('jeden Tag um 8 Uhr abends')).toBe('20:00');
    expect(timeOf('freitags halb 7 abends')).toBe('18:30');
    expect(timeOf('every day at 9 in the evening')).toBe('21:00');
  });
});

describe('the part of the day next to the time', () => {
  it.each([
    ['Jeden Freitagabend um 8 Uhr Bericht', '20:00'], ['Sonntagnachmittag um 3 Uhr Bericht', '15:00'],
    ['Montagabends um 7 Uhr Bericht', '19:00'], ['every evening at 8 report', '20:00'],
    ['every Friday evening at 8 report', '20:00'], ['every night at 9 report', '21:00'], ['every night at 2 backup', '02:00'],
    // Only what the task is about.
    ['montags um 8 Uhr die Mails von Freitagabend', '08:00'],
    ['Fasse jeden Montag um 8 Uhr zusammen, was am Freitagabend lief', '08:00'],
    ['every Monday at 8 a summary of what happened on Friday evening', '08:00'],
    ['Am Freitagabend um 8 Uhr Pizza', '20:00'], ['Um 8 Uhr am Freitagabend Pizza', '20:00'], ['at 8 on Friday evening pizza', '20:00'],
    ['Jede Nacht um 11 Uhr Backup', '23:00'], ['Jede Nacht um 2 Uhr Backup', '02:00'], ['heute Nacht um 12 Uhr Backup', '00:00'],
    // Twelve at night is midnight, twelve by day is noon.
    ['Jede Nacht um 12 Uhr Backup', '00:00'], ['um 12 Uhr nachts Backup', '00:00'], ['every night at 12 backup', '00:00'],
    ['täglich um 12 Uhr Bericht', '12:00'], ['um 12 Uhr mittags die Protokolle, die nachts entstehen', '12:00'],
  ])('%s -> %s', (text, time) => expect(planTime(text)).toBe(time));
});
