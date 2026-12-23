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
