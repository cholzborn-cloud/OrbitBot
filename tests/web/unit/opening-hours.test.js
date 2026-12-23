import { describe, expect, it } from 'vitest';
import { openNow, weekHours, weekRows } from '../../../crates/server/assets/core/opening-hours.js';

const at = iso => new Date(iso); // all in winter: Berlin is UTC+1
describe('opening hours from OpenStreetMap', () => {
  it('reads days, ranges, several times and closed days', () => {
    expect(weekHours('Mo-Fr 08:00-18:00; Sa 10:00-14:00,15:00-18:00; Su off')).toEqual([...Array(5).fill([[480, 1080]]), [[600, 840], [900, 1080]], []]);
    expect(weekHours('Tu-Su 09:00-18:00')[0]).toEqual([]);
    expect(weekHours('08:00-17:00').every(day => day[0][0] === 480)).toBe(true);
    expect(weekHours('24/7')[3]).toEqual([[0, 1440]]);
    expect(weekHours('Sa-Mo 10:00-12:00').map(day => day.length)).toEqual([1, 0, 0, 0, 0, 1, 1]);
    expect(weekHours('Su-Th 18:00-01:00, Fr,Sa 18:00-03:00')).toEqual([...Array(4).fill([[1080, 1500]]), [[1080, 1620]], [[1080, 1620]], [[1080, 1500]]]);
  });

  it('leaves out holidays and seasons, and says null for what it does not know', () => {
    expect(weekHours('Mo-Su 10:00-20:00; PH off; Dec 24 10:00-14:00')).toEqual(Array(7).fill([[600, 1200]]));
    expect(weekHours('Mo-Fr,PH 10:00-20:00')[5]).toEqual([]);
    for (const text of ['', null, 'by appointment', 'sunrise-sunset', 'Mo-Fr', 'nach Vereinbarung 10:00-12:00']) expect(weekHours(text), String(text)).toBe(null);
  });

  it('knows on the clock of the place whether it is open', () => {
    const week = weekHours('Mo-Fr 08:00-18:00; Sa 10:00-18:00');
    expect(openNow(week, 'DE', at('2026-12-18T08:00:00Z'))).toEqual({ open: true, text: 'bis 18:00' }); // Friday 9:00 in Berlin
    expect(openNow(week, 'de', at('2026-12-18T06:00:00Z'))).toEqual({ open: false, text: 'öffnet 8:00' });
    expect(openNow(week, 'DE', at('2026-12-18T19:00:00Z'))).toEqual({ open: false, text: 'öffnet morgen 10:00' });
    expect(openNow(week, 'DE', at('2026-12-19T19:00:00Z'))).toEqual({ open: false, text: 'öffnet Montag 8:00' });
    expect(openNow(week, 'JP', at('2026-12-18T08:30:00Z'))).toEqual({ open: true, text: 'bis 18:00' }); // 17:30 in Tokyo
    expect(openNow(week, 'US', at('2026-12-18T08:00:00Z'))).toBe(null); // several clocks
    expect(openNow(null, 'DE')).toBe(null);
  });

  it('a bar that closes after midnight is still open', () => {
    const week = weekHours('Fr,Sa 18:00-03:00');
    expect(openNow(week, 'DE', at('2026-12-19T00:30:00Z'))).toEqual({ open: true, text: 'bis 3:00' }); // Saturday 1:30, Friday's night
    expect(openNow(week, 'DE', at('2026-12-18T20:00:00Z'))).toEqual({ open: true, text: 'bis 3:00' });
    expect(openNow(week, 'DE', at('2026-12-19T03:00:00Z'))).toEqual({ open: false, text: 'öffnet 18:00' });
  });

  it('gives the table of the week with today marked', () => {
    const rows = weekRows(weekHours('Mo-Sa 10:00-20:00'), 'DE', at('2026-12-18T08:00:00Z'));
    expect(rows[0]).toEqual({ name: 'Montag', text: '10:00–20:00', today: false });
    expect(rows[4].today).toBe(true);
    expect(rows[6]).toEqual({ name: 'Sonntag', text: 'Geschlossen', today: false });
  });
});
