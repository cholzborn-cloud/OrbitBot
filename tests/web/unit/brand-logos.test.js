import { describe, expect, it } from 'vitest';
import { brandOf, byDomain, byIata, byName, cardBrand, hostOf, iataOf, logoHtml, siteLabel } from '../../../crates/server/assets/core/brand-logos.js';
import { MARKS } from '../../../crates/server/assets/core/brand-marks.js';

describe('vendored marks', () => {
  it('every mark is one safe path with a #rrggbb ink', () => {
    for (const [key, m] of Object.entries(MARKS)) {
      expect(m.d, key).toMatch(/^[0-9a-zA-Z.\-\s,]+$/);
      expect(m.ink, key).toMatch(/^#[0-9A-F]{6}$/);
      if (m.tile) expect(m.tile, key).toMatch(/^#[0-9A-F]{6}$/);
    }
  });
  it('covers the brands the cards meet most', () => {
    for (const key of ['lufthansa', 'easyjet', 'ryanair', 'dhl', 'dpd', 'ups', 'hermes', 'zalando', 'ikea', 'bookingdotcom', 'airbnb', 'visa', 'mastercard', 'paypal', 'deutschebahn']) expect(MARKS[key], key).toBeTruthy();
  });
});

describe('flights by IATA code', () => {
  it('reads the code from LH, LH 400 and lh400', () => {
    expect(iataOf('LH')).toBe('LH');
    expect(iataOf('LH 400')).toBe('LH');
    expect(iataOf('lh400')).toBe('LH');
    expect(iataOf('Lufthansa')).toBe('');
  });
  it('maps codes, also the second codes of one airline', () => {
    expect(byIata('LH')).toBe('lufthansa');
    expect(byIata('U2')).toBe('easyjet');
    expect(byIata('EC')).toBe('easyjet');
    expect(byIata('FR')).toBe('ryanair');
    expect(byIata('W6')).toBe('wizzair');
    expect(byIata('DY')).toBe('norwegian');
    expect(byIata('ZZ')).toBeNull();
  });
  it('an airline without a mark gets its own site for the favicon', () => {
    expect(brandOf({ code: 'EW', name: 'Eurowings', kinds: ['air'] })).toEqual({ site: 'eurowings.com', name: 'Eurowings' });
    expect(brandOf({ code: 'DE', name: 'Condor', kinds: ['air'] })).toEqual({ site: 'condor.com', name: 'Condor' });
    expect(brandOf({ code: 'TAP', name: 'Tap Air Portugal', kinds: ['air'] })).toEqual({ site: 'flytap.com', name: 'Tap Air Portugal' });
    expect(brandOf({ name: 'Tapas Bar', kinds: ['shop'] })).toBeNull();
  });
  it('falls back to the airline name', () => {
    expect(brandOf({ code: 'XX', name: 'Turkish Airlines', kinds: ['air'] })).toEqual({ mark: 'turkishairlines', name: 'Turkish Airlines' });
  });
});

describe('names match whole words only', () => {
  it('finds the carrier in longer names', () => {
    expect(byName('DHL Paket', ['post'])).toBe('dhl');
    expect(byName('dhl express', ['post'])).toBe('dhl');
    expect(byName('Deutsche Post DHL', ['post'])).toBe('deutschepost');
    expect(byName('Hermes Germany', ['post'])).toBe('hermes');
    expect(byName('Hilton Garden Inn Frankfurt', ['stay'])).toBe('hilton');
    expect(byName('H&M', ['shop'])).toBe('handm');
    expect(byName('Apple Pay')).toBe('applepay');
  });
  it('no false hits inside other words', () => {
    expect(byName('Groupshop', ['post'])).toBeNull();
    expect(byName('admin', ['shop'])).toBeNull();
    expect(byName('Bottom', ['shop'])).toBeNull();
    expect(byName('', ['shop'])).toBeNull();
  });
  it('kinds keep brands apart', () => {
    expect(byName('United Colors of Benetton', ['shop'])).toBeNull();
    expect(byName('United', ['air'])).toBe('unitedairlines');
  });
});

describe('web addresses', () => {
  it('host and label', () => {
    expect(hostOf('https://www.zalando.de/schuhe')).toBe('zalando.de');
    expect(hostOf('zalando.de')).toBe('zalando.de');
    expect(hostOf('javascript:alert(1)')).toBe('');
    expect(hostOf('localhost')).toBe('');
    expect(hostOf('127.0.0.1')).toBe('');
    expect(siteLabel('shop.zalando.de')).toBe('zalando');
    expect(siteLabel('amazon.co.uk')).toBe('amazon');
  });
  it('maps shop domains', () => {
    expect(byDomain('zalando.de')).toBe('zalando');
    expect(byDomain('www.booking.com')).toBe('bookingdotcom');
    expect(byDomain('hm.com')).toBe('handm');
    expect(byDomain('example.com')).toBeNull();
  });
  it('an unknown shop with a domain gets its favicon', () => {
    expect(brandOf({ name: 'Radhaus', domain: 'radhaus-nord.de', kinds: ['shop'] })).toEqual({ site: 'radhaus-nord.de', name: 'Radhaus', cached: true });
    expect(brandOf({ name: 'Ein Laden', kinds: ['shop'] })).toBeNull();
  });
  it('a big shop is known by its whole name, never by a word in another one', () => {
    for (const name of ['Thomann', 'thomann.de', 'THOMANN']) expect(brandOf({ name, kinds: ['shop'] }), name).toEqual({ site: 'thomann.de', name });
    expect(brandOf({ name: 'Amazon', kinds: ['shop'] })).toEqual({ site: 'amazon.de', name: 'Amazon' });
    for (const name of ['Expert Fahrradladen', 'constructor', 'Obi-Wan Shop']) expect(brandOf({ name, kinds: ['shop'] }), name).toBeNull();
    expect(brandOf({ name: 'Expert', kinds: ['air'] })).toBeNull();
  });
});

describe('card scheme from the first digits', () => {
  it('reads the common schemes', () => {
    expect(cardBrand('4242 4242 4242 4242')).toBe('visa');
    expect(cardBrand('5555555555554444')).toBe('mastercard');
    expect(cardBrand('2223003122003222')).toBe('mastercard');
    expect(cardBrand('378282246310005')).toBe('americanexpress');
    expect(cardBrand('6011111111111117')).toBe('discover');
    expect(cardBrand('3566002020360505')).toBe('jcb');
    expect(cardBrand('30569309025904')).toBe('dinersclub');
    expect(cardBrand('')).toBeNull();
    expect(cardBrand('9999')).toBeNull();
  });
});

describe('drawing', () => {
  it('a known brand is an SVG with the brand name for screen readers', () => {
    const html = logoHtml({ code: 'LH', name: 'Lufthansa', kinds: ['air'] }, { letter: 'LH', label: true });
    expect(html).toContain('<svg');
    expect(html).toContain('aria-label="Lufthansa"');
    expect(html).toContain(MARKS.lufthansa.ink);
    expect(html).not.toContain('style=');
  });
  it('a site brand is the favicon over the letter badge', () => {
    const html = logoHtml({ code: 'EW', name: 'Eurowings', kinds: ['air'] }, { letter: 'EW', color: '#a4195e' });
    expect(html).toContain('src="/api/logos/eurowings.com"');
    expect(html).toContain('data-c="#a4195e"');
    expect(html).toContain('<span>EW</span>');
  });
  it('a domain or link from the card itself only shows a kept favicon: displaying a card never makes the server call it', () => {
    for (const target of [{ name: 'Laden', domain: 'tracker-123.example.com', kinds: ['shop'] }, { name: 'Laden', url: 'https://tracker-123.example.com/p/1', kinds: ['shop'] }]) {
      const html = logoHtml(target, { letter: 'L' });
      expect(html).toContain('src="/api/logos/tracker-123.example.com?cached=1"');
    }
    // A carrier from the list is fetched.
    expect(logoHtml({ name: 'GLS', kinds: ['parcel'] }, { letter: 'G' })).toContain('src="/api/logos/gls-pakete.de"');
  });
  it('an unknown brand keeps the letter badge and escapes it', () => {
    const html = logoHtml({ name: '<b>X</b>', kinds: ['shop'] }, { letter: '<b' });
    expect(html).not.toContain('<b');
    expect(html).not.toContain('<svg');
  });
  it('the favicon removes itself when the server has none', async () => {
    const box = document.createElement('div');
    box.innerHTML = logoHtml({ domain: 'nothing.invalid', name: 'Nix', kinds: ['shop'] }, { letter: 'N' });
    document.body.append(box);
    await new Promise(resolve => box.querySelector('img').addEventListener('error', () => setTimeout(resolve, 0), { once: true }));
    expect(box.querySelector('img')).toBeNull();
    expect(box.querySelector('.brand-site')).toBeNull();
    expect(box.textContent).toBe('N');
    box.remove();
  });
});

describe('a favicon the server does not have', () => {
  it('is asked once: after its 404 the next render shows the badge or globe without a new request', async () => {
    const { logoSrc } = await import('../../../crates/server/assets/core/brand-logos.js');
    const { linkIconHtml } = await import('../../../crates/server/assets/core/markdown.js');
    const host = `kein-logo-${Date.now()}.example`;
    const box = document.createElement('div');
    document.body.append(box);
    box.innerHTML = linkIconHtml(`https://${host}/seite`);
    const image = box.querySelector('img[data-logo]');
    expect(image).toBeTruthy();
    await new Promise(done => { image.addEventListener('error', done, { once: true }); image.loading = 'eager'; });
    await Promise.resolve();
    expect(box.querySelector('img[data-logo]')).toBeNull();
    expect(logoSrc(host, true)).toBe('');
    box.innerHTML = linkIconHtml(`https://${host}/andere-seite`);
    expect(box.querySelector('img')).toBeNull();
    expect(box.querySelector('svg')).toBeTruthy();
    expect(logoHtml({ domain: host, name: 'Kein Logo' })).not.toContain('<img');
    expect(logoSrc(`anderes-${host}`, true)).toBe(`/api/logos/anderes-${encodeURIComponent(host)}?cached=1`);
    box.remove();
  });
});
