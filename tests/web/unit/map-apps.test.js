import { describe, expect, it } from 'vitest';
import { mapLink, telLink } from '../../../crates/server/assets/core/map-apps.js';

describe('links to the map apps and the phone', () => {
  const place = { name: 'Café & Bar', address: 'Müllerstraße 23, 80469 München', lat: 48.1311, lon: 11.5709 };

  it('names the place and its point, with everything escaped', () => {
    expect(mapLink('maps', place)).toBe('maps://?address=M%C3%BCllerstra%C3%9Fe%2023%2C%2080469%20M%C3%BCnchen&q=Caf%C3%A9%20%26%20Bar&ll=48.1311,11.5709');
    expect(mapLink('maps', { ...place, address: '' })).toBe('maps://?q=Caf%C3%A9%20%26%20Bar&sll=48.1311,11.5709');
    expect(mapLink('waze', place)).toContain('&ll=48.1311,11.5709');
    for (const scheme of ['maps', 'comgooglemaps', 'waze', 'om', 'citymapper', 'here-route', 'magicearth']) expect(new URL(mapLink(scheme, place)).protocol).toBe(`${scheme}:`);
  });

  it('searches by name without a point; an app that needs one is left out', () => {
    const lost = { name: 'Bar', address: '', lat: NaN, lon: NaN };
    expect(mapLink('maps', lost)).toBe('maps://?q=Bar');
    expect(mapLink('om', lost)).toBe('');
    expect(mapLink('javascript', place)).toBe('');
  });

  it('reads phone numbers as people write them', () => {
    expect(telLink('+49 89 2428750')).toBe('tel:+49892428750');
    expect(telLink('+49 (0)89 / 242 87 50')).toBe('tel:+49892428750');
    expect(telLink('089/24 28 75-0')).toBe('tel:0892428750');
    expect(telLink('Tel. (089) 2428750; Fax 089 1')).toBe('tel:0892428750');
    for (const none of ['', null, 'auf Anfrage', '110', '1234567890123456789']) expect(telLink(none)).toBe('');
  });
});
