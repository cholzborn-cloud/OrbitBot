import { describe, expect, it } from 'vitest';
import { germanError } from '../../../crates/server/assets/core/ui.js';

// CC-12: the server answers `{error, code}`; the UI shows German by `code`. Every code the Rust sources can send
// must have its own German sentence, so rewording an English server text can never turn into the generic fallback.
const sources = import.meta.glob('../../../crates/server/src/**/*.rs', { query: '?raw', import: 'default', eager: true });
const FALLBACK = 'FALLBACK-SENTENCE';
const CALLS = /\b(?:coded|bad|not_found|conflict|upstream|timeout|forbidden)\(\s*(?:StatusCode::[A-Z_]+,\s*)?"([a-z][a-z_0-9]*)"/g;
// The codes of `status_code_name` in error.rs: read from the source, so a new status can never lack its German sentence.
const errorRs = Object.entries(sources).find(([file]) => file.endsWith('/error.rs'))[1];
const nameFn = errorRs.slice(errorRs.indexOf('pub fn status_code_name'), errorRs.indexOf('\nimpl ApiError'));
const STATUS_NAMES = [...nameFn.matchAll(/=>\s*"([a-z][a-z_0-9]*)"/g)].map(match => match[1]);
const codes = new Set(STATUS_NAMES);
for (const [file, raw] of Object.entries(sources)) {
  if (/\/tests?\//.test(file)) continue;
  const text = raw.replace(/^\s*\/\/.*$/gm, ''); // full-line comments show example calls (`coded(StatusCode::X, "code", …)`)
  for (const match of text.matchAll(CALLS)) codes.add(match[1]);
  for (const match of text.matchAll(/StatusCode::[A-Z_]+,\s*"([a-z][a-z_0-9]*)"/g)) codes.add(match[1]);
}

describe('germanError maps every server error code', () => {
  it('finds the codes in the server sources', () => {
    expect(codes.size).toBeGreaterThan(30);
    expect(STATUS_NAMES.length).toBeGreaterThanOrEqual(13);
    for (const code of ['bad_request', 'rate_limited', 'internal', 'upstream_failed']) expect(STATUS_NAMES, code).toContain(code);
    for (const code of ['name_required', 'orbi_working', 'upstream_timeout', 'allow_rule_not_possible']) expect(codes, code).toContain(code);
  });

  for (const code of [...codes].sort()) {
    it(`code ${code} has a German sentence`, () => {
      const text = germanError({ message: 'An English server text that must not be shown', code }, FALLBACK);
      expect(text).not.toBe(FALLBACK);
      expect(text).not.toMatch(/English server text/);
    });
  }

  it('"busy" from a program says nothing about an Orbi', () => {
    expect(germanError('Resource busy (os error 16)', FALLBACK)).toBe('Gerade ist noch etwas anderes im Gange. Versuch es gleich noch einmal.');
    expect(germanError('Orbi is working', FALLBACK)).toMatch(/weil der Orbi noch arbeitet/);
  });

  it('an unknown code still falls back to the text rules', () => {
    expect(germanError({ message: 'Name is required', code: 'something_new' }, FALLBACK)).toBe('Bitte gib einen Namen ein.');
    expect(germanError({ message: 'garbled', code: 'something_new' }, FALLBACK)).toBe(FALLBACK);
  });

  it('a generic code lets a known server text speak first (duplicate vault name)', () => {
    expect(germanError({ message: 'A secret with this name already exists', code: 'bad_request' }, FALLBACK)).toBe('Dieser Name ist schon vergeben.');
    expect(germanError({ message: 'garbled', code: 'bad_request' }, FALLBACK)).toMatch(/Da stimmt noch etwas nicht/);
    expect(germanError({ message: '', code: 'unprocessable' }, FALLBACK)).toMatch(/Da stimmt noch etwas nicht/);
  });

  it('a vault without its key says what to do', () => {
    const text = germanError({ message: 'The vault cannot be read: its key is missing or does not fit. Put vault.key back from the backup and restart OrbitBot.', code: 'bad_request' }, FALLBACK);
    expect(text).toMatch(/vault\.key aus deiner Sicherung/);
    expect(germanError({ message: 'Could not decrypt the vault entry', code: 'bad_request' }, FALLBACK)).toMatch(/beschädigt/);
  });

  it('a finished German sentence of the server passes a generic code, an unknown or technical one does not', () => {
    for (const message of ['Claude Code ist noch nicht installiert.', 'Diese Anmeldung läuft nicht mehr.', 'Diese Anmeldung nimmt keine Eingabe an.', 'Der Code ist ungültig.',
      'Das gehört zu einem Claude-Konto und ist kein API-Schlüssel. Wähl „Konto“, um dich damit anzumelden.', 'Für Diktieren ist nicht genug Platz auf dem Server. Es braucht 6 GB.', 'Warte, bis Diktieren fertig installiert ist.']) {
      expect(germanError({ message, code: 'bad_request' }, FALLBACK)).toBe(message);
    }
    for (const message of ['Das steht in keiner Liste der App.', 'Die Installation hat nicht geklappt (os error 2). Versuch es gleich nochmal.']) {
      expect(germanError({ message, code: 'bad_request' }, FALLBACK)).toMatch(/Da stimmt noch etwas nicht/);
    }
  });

  it('a generic code reads only input texts; a broad word in a 400 still reads as an input problem', () => {
    expect(germanError({ message: 'Name is required', code: 'bad_request' }, FALLBACK)).toBe('Bitte gib einen Namen ein.');
    expect(germanError({ message: 'text is required', code: 'bad_request' }, FALLBACK)).toBe('Bitte schreib einen Text.');
    for (const message of ['network address must be set', 'Secret not found', 'instruction missing', 'no such file', 'schedule field', 'port 502']) {
      expect(germanError({ message, code: 'bad_request' }, FALLBACK)).toMatch(/Da stimmt noch etwas nicht/);
    }
    // Without a code the broad rules still apply.
    expect(germanError({ message: 'Secret not found' }, FALLBACK)).toBe('Das gibt es nicht mehr.');
  });
});
