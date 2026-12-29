// The times of a routine in plain words, never "in den Stunden 14, 16 … zur Minute 00" (live run r5).
import { describe, expect, it } from 'vitest';
import { describeTimes } from '../../../crates/server/assets/routine-options.js';

const every = Array.from({ length: 24 }, (_, hour) => hour);

describe('the times of a routine', () => {
  it('names a step of hours with its first and last time', () => {
    expect(describeTimes([14, 16, 18, 20, 22], [0])).toBe('alle 2 Stunden von 14 Uhr bis 22 Uhr');
    expect(describeTimes([6, 9, 12, 15, 18], [30])).toBe('alle 3 Stunden von 6:30 Uhr bis 18:30 Uhr');
  });
  it('names a whole day without its hours', () => {
    expect(describeTimes(every.filter(hour => hour % 2 === 0), [0])).toBe('alle 2 Stunden');
    expect(describeTimes(every, [0])).toBe('jede Stunde');
    expect(describeTimes(every, [15])).toBe('jede Stunde zur Minute 15');
  });
  it('lists uneven hours as times and keeps the rest', () => {
    expect(describeTimes([7, 8, 12, 18, 21], [0])).toBe('um 7 Uhr, 8 Uhr, 12 Uhr, 18 Uhr und 21 Uhr');
    expect(describeTimes([8, 9, 10, 11, 12], [0])).toBe('stündlich von 8 Uhr bis 12 Uhr');
    expect(describeTimes([0, 12], [5, 15, 25, 35])).toContain('alle 10 Minuten von Minute 05 bis 35');
  });
});
