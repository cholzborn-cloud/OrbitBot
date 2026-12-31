import { describe, expect, it } from 'vitest';
import { openNow, openOn, weekHours, weekRows } from '../../../crates/server/assets/core/opening-hours.js';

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

  it('a comma adds hours to a day, a semicolon replaces them', () => {
    const both = [[480, 720], [840, 1080]];
    expect(weekHours('Mo-Fr 08:00-12:00, We 14:00-18:00').slice(0, 3)).toEqual([[[480, 720]], [[480, 720]], both]);
    expect(weekHours('Mo-Fr 08:00-12:00, Mo-Th 14:00-18:00')).toEqual([...Array(4).fill(both), [[480, 720]], [], []]);
    expect(weekHours('Mo-Fr 14:00-18:00, We 08:00-12:00')[2]).toEqual(both);
    expect(weekHours('Mo-Fr 08:00-12:00; We 14:00-18:00')[2]).toEqual([[840, 1080]]);
    expect(weekHours('Mo-Fr 08:00-18:00, We off')[2]).toEqual([]);
    expect(openNow(weekHours('Mo-Fr 08:00-12:00, We 14:00-18:00'), 'DE', at('2026-12-16T09:00:00Z'))).toEqual({ open: true, text: 'bis 12:00' });
  });

  it('times that overlap or touch become one', () => {
    const week = weekHours('Mo-Su 10:00-20:00, Fr 10:00-22:00');
    expect(week).toEqual([...Array(4).fill([[600, 1200]]), [[600, 1320]], [[600, 1200]], [[600, 1200]]]);
    expect(openNow(week, 'DE', at('2026-12-18T18:30:00Z'))).toEqual({ open: true, text: 'bis 22:00' }); // Friday 19:30
    expect(weekRows(week, 'DE', at('2026-12-18T18:30:00Z'))[4].text).toBe('10:00–22:00');
    expect(weekHours('Mo-Fr 08:00-20:00, We 10:00-12:00')[2]).toEqual([[480, 1200]]);
    expect(weekHours('Mo 08:00-12:00,12:00-18:00')[0]).toEqual([[480, 1080]]);
  });

  it('a place that is closed on all days has a week, too: closed', () => {
    for (const text of ['Mo-Su off', 'off', 'Mo-Fr off; Sa,Su closed']) expect(weekHours(text), text).toEqual(Array(7).fill([]));
    for (const text of ['Su off', 'PH off']) expect(weekHours(text), text).toBe(null); // nothing about the other days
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

  it('does not say open on a holiday or a date the source closes', () => {
    const on = (text, iso, country = 'DE') => openNow(weekHours(text), country, at(iso), text);
    const closed = { open: false, text: '' }, unsure = { open: null, text: '' };
    for (const text of ['Mo-Su 10:00-23:00; PH off', 'Mo-Su 10:00-23:00; Dec 24-26 off', 'Mo-Su 10:00-23:00; Dec 24,25 off', 'Mo-Su 10:00-23:00; Dec 25 off; Jan 01 off']) {
      expect(on(text, '2026-12-25T11:00:00Z'), text).toEqual(closed);
    }
    expect(on('Mo-Su 10:00-23:00; PH off', '2027-01-01T11:00:00Z')).toEqual(closed);
    expect(on('Mo-Su 10:00-23:00; PH off', '2027-03-26T11:00:00Z')).toEqual(closed); // Good Friday
    expect(on('Mo-Su 10:00-23:00; Dec 24-26 off', '2027-01-01T11:00:00Z')).toEqual({ open: true, text: 'bis 23:00' });
    expect(on('Mo-Su 10:00-23:00; PH off', '2026-12-28T11:00:00Z')).toEqual({ open: true, text: 'bis 23:00' });
    expect(on('Mo-Su 10:00-23:00; PH 12:00-14:00', '2026-12-25T11:30:00Z')).toEqual({ open: true, text: 'bis 14:00' });
    expect(on('Mo-Su 10:00-23:00; Dec 24 10:00-14:00', '2026-12-24T16:00:00Z')).toEqual({ open: false, text: '' });
    // A holiday of some states, a month range and a country whose holidays are not known here: no claim.
    expect(on('Mo-Su 10:00-23:00; PH off', '2027-01-06T11:00:00Z')).toEqual(unsure);
    expect(on('Mo-Su 10:00-23:00; Nov-Feb off', '2026-12-28T11:00:00Z')).toEqual(unsure);
    expect(on('Mo-Su 10:00-23:00; PH off', '2026-12-28T11:00:00Z', 'AT')).toEqual(unsure);
    expect(on('Mo-Sa 10:00-23:00; Su,PH off', '2026-12-27T11:00:00Z', 'AT').open).toBe(false); // a Sunday: closed either way
  });

  it('says whether a place is open on another day, holidays included', () => {
    const on = (hours, day, country = 'DE') => openOn(weekHours(hours), country, day, hours);
    expect(on('Mo-Fr 11:00-14:30, 17:00-22:30; Sa, Su 12:00-22:00', '2027-01-02')).toEqual({ open: true, text: '12:00–22:00' });
    expect(on('Mo-Fr 11:00-14:30, 17:00-22:30; Sa off', '2027-01-02')).toEqual({ open: false, text: '' });
    expect(on('Mo-Su 10:00-23:00; PH off', '2027-01-01')).toEqual({ open: false, text: '' });
    expect(on('Mo-Su 10:00-23:00; PH off', '2027-01-01', 'AT')).toBe(null); // its holidays are not known here
    expect(on('nach Lust', '2027-01-02')).toBe(null);
  });

  it('gives the table of the week with today marked', () => {
    const rows = weekRows(weekHours('Mo-Sa 10:00-20:00'), 'DE', at('2026-12-18T08:00:00Z'));
    expect(rows[0]).toEqual({ name: 'Montag', text: '10:00–20:00', today: false });
    expect(rows[4].today).toBe(true);
    expect(rows[6]).toEqual({ name: 'Sonntag', text: 'Geschlossen', today: false });
  });
});

describe('the night before and after a holiday', () => {
  const now = (text, iso) => openNow(weekHours(text), 'DE', at(iso), text);
  it('the next opening skips the holiday, and says nothing past a day that cannot be said', () => {
    expect(now('Mo-Sa 08:00-20:00; PH off', '2026-12-31T20:30:00Z')).toEqual({ open: false, text: 'öffnet Samstag 8:00' });
    expect(now('Mo-Sa 08:00-20:00; Dec 31 off', '2026-12-30T20:30:00Z')).toEqual({ open: false, text: 'öffnet Freitag 8:00' });
    expect(now('Mo-Sa 08:00-20:00; PH off', '2027-01-05T20:30:00Z')).toEqual({ open: false, text: '' }); // 6 January: some states only
  });

  it('no late night comes from a day the place did not open', () => {
    expect(now('Mo-Su 18:00-02:00; PH off', '2027-01-01T23:30:00Z')).toEqual({ open: false, text: 'öffnet 18:00' });
    expect(now('Mo-Su 18:00-02:00; PH off', '2027-01-02T23:30:00Z')).toEqual({ open: true, text: 'bis 2:00' });
  });
});
