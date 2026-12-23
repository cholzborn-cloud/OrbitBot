import { describe, expect, it } from 'vitest';
import {
  COUNTRIES, SECRET_FIELDS, SECRET_PLACEHOLDERS, VAULT_KIND_FIELDS, VAULT_REQUIRED, cardExpired, countryCode, countryName,
  luhn, parseExpiry, readableSiteName, secretLabel, vaultFieldError, vaultSummary,
} from '../../../crates/server/assets/core/secret-fields.js';

// The secure form in the chat and the Tresor form read the same table, so their words cannot drift apart again.
const sources = import.meta.glob('../../../crates/server/assets/{chat,settings}.js', { query: '?raw', import: 'default', eager: true });

describe('secret fields', () => {
  it('uses plain words: no "URL", no "Zusatzcode"', () => {
    expect(secretLabel('url')).toBe('Adresse der Website (optional)');
    expect(secretLabel('totp')).toBe('Schlüssel aus der Authenticator-App (optional)');
    for (const [label] of Object.values(SECRET_FIELDS)) expect(label).not.toMatch(/\bURL\b|Zusatzcode/);
  });
  it('a field says "(optional)" exactly when its kind can do without it', () => {
    for (const [kind, fields] of Object.entries(VAULT_KIND_FIELDS)) {
      for (const field of fields) {
        const optional = secretLabel(field, kind).includes('(optional)');
        expect(optional, `${kind}.${field}`).toBe(!VAULT_REQUIRED[kind].includes(field));
      }
    }
    for (const field of ['url', 'sites', 'totp', 'phone', 'email']) expect(secretLabel(field)).toContain('(optional)');
  });
  it('the one field of a key or a note has its own word, not "Wert"', () => {
    expect(secretLabel('value', 'api_key')).toBe('Schlüssel');
    expect(secretLabel('value', 'note')).toBe('Inhalt');
    expect(secretLabel('value')).toBe('Wert');
  });
  it('an unknown field shows its name', () => {
    expect(secretLabel('pin')).toBe('pin');
  });
  it('no placeholder looks like a saved address or card (it would read as a value in the edit form)', () => {
    for (const field of ['name', 'street', 'zip', 'city', 'country', 'phone', 'number', 'cvc']) expect(SECRET_PLACEHOLDERS[field], field).toBeUndefined();
  });
  it('chat.js and settings.js keep no table of their own', () => {
    expect(Object.keys(sources)).toHaveLength(2);
    for (const raw of Object.values(sources)) {
      expect(raw).not.toMatch(/const (SECRET_FIELDS|VAULT_KIND_FIELDS)\s*=/);
      expect(raw).toContain("from './core/secret-fields.js'");
    }
  });
});

describe('Tresor form checks', () => {
  it('asks for every field a kind needs, unless an empty field keeps a saved value', () => {
    expect(vaultFieldError('address', 'zip', '')).toBe('Fülle „Postleitzahl“ aus.');
    expect(vaultFieldError('address', 'phone', '')).toBe('');
    expect(vaultFieldError('login', 'password', '', { keep: true })).toBe('');
    expect(vaultFieldError('payment_card', 'expiry', '')).toBe('Fülle „Gültig bis“ aus.');
  });
  it('checks a card like the pay card does: Luhn, MM/JJ, 3 or 4 digits', () => {
    expect(luhn('4242 4242 4242 4242')).toBe(true);
    expect(luhn('4242 4242 4242 4241')).toBe(false);
    expect(luhn('1234')).toBe(false);
    expect(luhn('4242-abcd-4242-4242')).toBe(false);
    expect(vaultFieldError('payment_card', 'number', '12')).toContain('Kartennummer');
    expect(parseExpiry('08/29')).toEqual({ month: 8, year: 2029 });
    expect(parseExpiry('08/2029')).toEqual({ month: 8, year: 2029 });
    expect(parseExpiry('13/29')).toBeNull();
    expect(parseExpiry('0829')).toBeNull();
    expect(vaultFieldError('payment_card', 'cvc', '12')).toContain('3 oder 4');
    expect(vaultFieldError('payment_card', 'cvc', '1234')).toBe('');
    expect(vaultFieldError('address', 'email', 'kein-at')).toContain('E-Mail');
  });
  it('knows when a card is expired', () => {
    const now = new Date(2026, 11, 15);
    expect(cardExpired('12/26', now)).toBe(false);
    expect(cardExpired('11/26', now)).toBe(true);
    expect(cardExpired('quatsch', now)).toBe(false);
  });
});

describe('Tresor rows', () => {
  it('a country is saved as its code; an old name still finds it', () => {
    expect(COUNTRIES[0]).toEqual(['DE', 'Deutschland']);
    expect(countryCode('de')).toBe('DE');
    expect(countryCode('Deutschland')).toBe('DE');
    expect(countryCode('Austria')).toBe('AT');
    expect(countryCode('Italien')).toBe('');
    expect(countryName('CH')).toBe('Schweiz');
    expect(countryName('Italien')).toBe('Italien');
  });
  it('an address shows in full, a card only as scheme, last four digits, expiry and holder', () => {
    expect(vaultSummary('address', { name: 'Berta Beispiel', street: 'Hauptstraße 5', zip: '10115', city: 'Berlin', country: 'DE', phone: '', email: '' }))
      .toEqual(['Berta Beispiel', 'Hauptstraße 5, 10115 Berlin, Deutschland']);
    const now = new Date(2026, 11, 15);
    expect(vaultSummary('payment_card', { brand: 'visa', last4: '4242', expiry: '08/29', holder: 'Berta' }, now)).toEqual(['Visa •••• 4242 · gültig bis 08/29', 'Berta']);
    expect(vaultSummary('payment_card', { brand: null, last4: '1111', expiry: '01/24', holder: '' }, now)).toEqual(['Karte •••• 1111 · abgelaufen seit 01/24']);
    expect(vaultSummary('login', { password: 'nie' })).toEqual([]);
    expect(vaultSummary('address', null)).toEqual([]);
  });
});

describe('readableSiteName', () => {
  it('turns a name made from the address into the plain host', () => {
    expect(readableSiteName('localhost4271', 'http://localhost:4271')).toBe('localhost');
    expect(readableSiteName('www.moodle.schulportal.example', 'https://www.moodle.schulportal.example')).toBe('moodle.schulportal.example');
    expect(readableSiteName('moodleschulportalexample', 'https://moodle.schulportal.example')).toBe('moodle.schulportal.example');
  });
  it('keeps a real word the Orbi chose, and falls back to the name without a site', () => {
    expect(readableSiteName('moodle', 'https://auth.schulportal.example')).toBe('moodle');
    expect(readableSiteName('Netflix', '')).toBe('Netflix');
    expect(readableSiteName('localhost4271', '')).toBe('localhost4271');
  });
});
