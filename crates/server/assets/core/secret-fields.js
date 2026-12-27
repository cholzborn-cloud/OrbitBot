// The fields of a vault entry: one table for the Tresor form (settings.js) and the secure form in the chat (chat.js),
// so both always use the same plain words (UI audit: "Adresse der Website", "Schlüssel aus der Authenticator-App").
// Every field a kind can do without says "(optional)"; the fields each kind needs are in VAULT_REQUIRED.
import { t } from './i18n.js';
import { MARKS } from './brand-marks.js';

/** Label, input type and autocomplete per field. An address is visible (ADR 31 D4); card values, logins and notes stay masked. */
export const SECRET_FIELDS = {
  url: [t('Adresse der Website (optional)', 'Website address (optional)'), 'url'],
  sites: [t('Darf auch auf diesen Seiten genutzt werden (optional)', 'May also be used on these sites (optional)'), 'text'],
  username: [t('Benutzername', 'Username'), 'text'],
  password: [t('Passwort', 'Password'), 'password'],
  totp: [t('Schlüssel aus der Authenticator-App (optional)', 'Key from the authenticator app (optional)'), 'password'],
  value: [t('Wert', 'Value'), 'password'],
  number: [t('Kartennummer', 'Card number'), 'password', 'cc-number'],
  expiry: [t('Gültig bis (MM/JJ)', 'Valid until (MM/YY)'), 'text', 'cc-exp'],
  cvc: [t('Prüfnummer (optional, wird gespeichert)', 'Security code (optional, gets saved)'), 'password', 'cc-csc'],
  holder: [t('Name auf der Karte', 'Name on the card'), 'text', 'cc-name'],
  name: [t('Vor- und Nachname', 'Full name'), 'text', 'name'],
  street: [t('Straße und Hausnummer', 'Street and number'), 'text', 'street-address'],
  zip: [t('Postleitzahl', 'Zip code'), 'text', 'postal-code'],
  city: [t('Ort', 'City'), 'text', 'address-level2'],
  country: [t('Land', 'Country'), 'text', 'country'],
  phone: [t('Telefon (optional)', 'Phone (optional)'), 'tel', 'tel'],
  email: [t('E-Mail (optional)', 'Email (optional)'), 'email', 'email'],
};

/** Example text per field: shapes only ("MM/JJ", "name@example.com"). A real-looking address would read as a saved value. */
export const SECRET_PLACEHOLDERS = {
  url: t('https://beispiel.de', 'https://example.com'), sites: t('beispiel.de, konto.beispiel.de', 'example.com, account.example.com'),
  username: t('Name oder E-Mail', 'Name or email'), totp: t('Nur wenn die Website Einmal-Codes nutzt', 'Only if the website uses one-time codes'),
  value: t('Hier einfügen', 'Paste here'), expiry: t('MM/JJ', 'MM/YY'), holder: t('Wie auf der Karte', 'As on the card'), email: 'name@example.com',
};

/** The fields of each kind, in the order the Tresor form shows them. */
export const VAULT_KIND_FIELDS = {
  login: ['url', 'username', 'password', 'totp', 'sites'],
  api_key: ['value'],
  payment_card: ['number', 'holder', 'expiry', 'cvc'],
  note: ['value'],
  address: ['name', 'street', 'zip', 'city', 'country', 'phone', 'email'],
};

/** The fields each kind cannot do without: what a login, a purchase or a delivery needs. */
export const VAULT_REQUIRED = {
  login: ['username', 'password'],
  api_key: ['value'],
  payment_card: ['number', 'holder', 'expiry'],
  note: ['value'],
  address: ['name', 'street', 'zip', 'city', 'country'],
};

/** A clearer word for the one field of a kind than "Wert". */
const KIND_LABELS = { api_key: { value: t('Schlüssel', 'Key') }, note: { value: t('Inhalt', 'Content') } };

/** The label of a field (of `kind`, when it has its own word), or the field name for an unknown one. */
export const secretLabel = (field, kind = '') => KIND_LABELS[kind]?.[field] || SECRET_FIELDS[field]?.[0] || field;

/** Countries for the address forms (chat and Tresor): ISO code and name. The code is what is saved. */
export const COUNTRIES = [['DE', t('Deutschland', 'Germany')], ['AT', t('Österreich', 'Austria')], ['CH', t('Schweiz', 'Switzerland')], ['NL', t('Niederlande', 'Netherlands')], ['FR', t('Frankreich', 'France')]];
// German and English names per code: an address saved as text ("Deutschland") before the dropdown still finds its code.
const COUNTRY_WORDS = { DE: ['deutschland', 'germany'], AT: ['österreich', 'oesterreich', 'austria'], CH: ['schweiz', 'switzerland'], NL: ['niederlande', 'netherlands'], FR: ['frankreich', 'france'] };

/** The ISO code of a saved country (a code or a name), or '' when it is none of COUNTRIES. */
export function countryCode(value) {
  const text = String(value ?? '').trim();
  const upper = text.toUpperCase();
  if (COUNTRIES.some(([code]) => code === upper)) return upper;
  const lower = text.toLowerCase();
  return Object.entries(COUNTRY_WORDS).find(([, words]) => words.includes(lower))?.[0] || '';
}

/** A saved country in words: the name of a known code, else the saved text. */
export const countryName = value => COUNTRIES.find(([code]) => code === countryCode(value))?.[1] || String(value ?? '').trim();

/** The Luhn check of a card number, like the server's pay check (12 to 19 digits; spaces and dashes allowed). */
export function luhn(value) {
  const text = String(value ?? '').trim(), digits = text.replace(/\D/g, '');
  if (!/^[\d\s-]+$/.test(text) || digits.length < 12 || digits.length > 19) return false;
  let sum = 0;
  [...digits].reverse().forEach((char, index) => {
    let digit = Number(char);
    if (index % 2) { digit *= 2; if (digit > 9) digit -= 9; }
    sum += digit;
  });
  return sum % 10 === 0;
}

/** `{ month, year }` of an expiry "MM/JJ" or "MM/JJJJ", or null. */
export function parseExpiry(value) {
  const match = /^(\d{2})\s*\/\s*(\d{2}|\d{4})$/.exec(String(value ?? '').trim());
  if (!match) return null;
  const month = Number(match[1]), year = match[2].length === 2 ? 2000 + Number(match[2]) : Number(match[2]);
  return month >= 1 && month <= 12 ? { month, year } : null;
}

/** True when a card's last valid month is over. An unreadable expiry is never called expired. */
export function cardExpired(expiry, now = new Date()) {
  const parsed = parseExpiry(expiry);
  return !!parsed && parsed.year * 12 + parsed.month < now.getFullYear() * 12 + now.getMonth() + 1;
}

/** A website a sign-in can open: http(s), no spaces; without "http" the name needs a dot ("nas" alone is just a word). */
function usableAddress(text) {
  if (/\s/.test(text)) return false;
  const bare = !text.includes('://');
  try {
    const url = new URL(bare ? `https://${text}` : text);
    return /^https?:$/.test(url.protocol) && (!bare || /[.[]/.test(url.hostname) || url.hostname === 'localhost');
  } catch { return false; }
}

/**
 * What is wrong with one field of a Tresor form, as a sentence, or '' when it is fine. `keep`: an empty field keeps
 * its saved value (a masked field while editing), so empty is fine there.
 */
export function vaultFieldError(kind, field, value, { keep = false } = {}) {
  const text = String(value ?? '').trim();
  const label = secretLabel(field, kind).replace(/ \((optional[^)]*|MM\/JJ|MM\/YY)\)$/, '');
  if (!text) return VAULT_REQUIRED[kind]?.includes(field) && !keep ? t(`Fülle „${label}“ aus.`, `Fill in “${label}”.`) : '';
  if (field === 'number' && !luhn(text)) return t('Die Kartennummer stimmt nicht. Prüf die Ziffern.', 'The card number is not valid. Check the digits.');
  if (field === 'expiry' && !parseExpiry(text)) return t('Gültig bis braucht die Form MM/JJ, zum Beispiel 08/29.', 'Valid until needs the form MM/YY, for example 08/29.');
  if (field === 'cvc' && !/^\d{3,4}$/.test(text)) return t('Die Prüfnummer hat 3 oder 4 Ziffern.', 'The security code has 3 or 4 digits.');
  if (field === 'url' && !usableAddress(text)) return t('Die Website-Adresse stimmt nicht, zum Beispiel https://beispiel.de.', 'The website address is not valid, for example https://example.com.');
  // Base32 as the server reads it: letters and 2 to 7, spaces and "=" allowed.
  if (field === 'totp' && !(/^[a-z2-7\s=]+$/i.test(text) && text.replace(/[\s=]/g, '').length > 1)) return t('Der Authenticator-Schlüssel stimmt nicht. Er besteht aus Buchstaben und den Ziffern 2 bis 7.', 'The authenticator key is not valid. It has letters and the digits 2 to 7.');
  if (field === 'email' && !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(text)) return t('Die E-Mail-Adresse stimmt nicht.', 'The email address is not valid.');
  return '';
}

/** The card scheme's name ("Visa"), or the plain word. */
export const cardBrandName = brand => (MARKS[brand]?.kind === 'pay' ? MARKS[brand].name : t('Karte', 'Card'));

/**
 * The lines a Tresor row shows under the entry's name, from the visible facts (`secrets/{id}/form-values`):
 * an address in full; a card as scheme, last four digits, expiry and holder. Never a secret value.
 */
export function vaultSummary(kind, facts, now = new Date()) {
  if (!facts) return [];
  if (kind === 'address') {
    const place = [facts.street, [facts.zip, facts.city].filter(Boolean).join(' '), countryName(facts.country)].filter(Boolean).join(', ');
    return [facts.name, place].filter(Boolean);
  }
  if (kind === 'payment_card') {
    const expiry = !facts.expiry ? '' : cardExpired(facts.expiry, now) ? t(`abgelaufen seit ${facts.expiry}`, `expired ${facts.expiry}`) : t(`gültig bis ${facts.expiry}`, `valid until ${facts.expiry}`);
    return [[`${cardBrandName(facts.brand)} •••• ${facts.last4 || '····'}`, expiry].filter(Boolean).join(' · '), facts.holder].filter(Boolean);
  }
  return [];
}

/** The name a person reads on a login card. A name the Orbi made up from the address ("localhost4271", "www.moodle.schulportal.example")
 *  is replaced by the website's host without port and "www."; a real word the Orbi chose ("moodle") stays. `site` is the card's
 *  bound website ("https://auth.schulportal.example:8443") or ''. */
export function readableSiteName(name, site) {
  const given = String(name || '').trim();
  const host = String(site || '').replace(/^[a-z]+:\/\//i, '').replace(/[/?#].*$/, '').replace(/:\d+$/, '').replace(/^www\./i, '');
  const squash = text => String(text || '').toLowerCase().replace(/^https?/, '').replace(/^www/, '').replace(/[^a-z0-9]/g, '');
  const fromAddress = /[.:/]/.test(given) || /^[a-z]+\d{3,}$/i.test(given);
  if (host && (!given || fromAddress || squash(given) === squash(host))) return host;
  return given.replace(/^www\./i, '').replace(/:\d+$/, '') || host;
}
