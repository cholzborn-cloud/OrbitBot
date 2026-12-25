import { afterEach, describe, expect, it, vi } from 'vitest';
import { store } from '../../../crates/server/assets/core/app.js';
import { callableName, mountPrograms, programStatus, serverName } from '../../../crates/server/assets/providers.js';

// Settings → Programme (providers.js): one plain status line per program, from GET /api/harnesses/auth.
describe('programStatus', () => {
  it('says that Google holds a signed-in account back, not that it is signed out', () => {
    expect(programStatus({ id: 'antigravity', state: 'login', reason: 'verify', canLogin: true })).toBe('Google-Konto bestätigen');
  });
  it('keeps the other states', () => {
    expect(programStatus({ state: 'login', reason: 'expired' })).toBe('Anmeldung abgelaufen');
    expect(programStatus({ state: 'unknown', reason: 'no_answer', canLogin: true })).toBe('Gerade nicht prüfbar');
    expect(programStatus({ state: 'login' })).toBe('Nicht angemeldet');
    expect(programStatus({ state: 'login', keyInvalid: true, reason: 'verify' })).toBe('Dein Schlüssel wurde abgelehnt');
    expect(programStatus({ state: 'ok', via: 'key' })).toBe('Nutzt deinen eigenen Schlüssel');
    expect(programStatus({ state: 'ok' })).toBe('Angemeldet');
    expect(programStatus({ state: 'missing' })).toBe('Nicht installiert');
    expect(programStatus({ state: 'missing', installing: true })).toBe('Wird geladen …');
    expect(programStatus({ state: 'missing', installing: true, progress: 0.439 })).toBe('Wird geladen … 43 %');
  });
});

describe('serverName', () => {
  it('keeps letters, digits, - and _', () => {
    expect(serverName('Mein Wetter-Dienst!')).toBe('Mein-Wetter-Dienst');
    expect(serverName('Größe_1')).toBe('Groesse_1');
  });
  it('refuses a name under which no Orbi could call a tool', () => {
    for (const name of ['mein__server', 'abc_', 'Composio']) expect(callableName(name), name).toBe(false);
    for (const name of ['mein_server', '_mein', 'github', 'composio-2']) expect(callableName(name), name).toBe(true);
  });
});

// ADR 37: Claude Code's account and an API key are equal choices, in settings and in setup (compact).
describe('the Claude Code panel', () => {
  afterEach(() => { vi.unstubAllGlobals(); document.body.replaceChildren(); });
  const open = async (entry, options) => {
    store.set({ serverState: { harnesses: ['claude'], defaultHarness: 'claude' } });
    vi.stubGlobal('fetch', vi.fn(async url => Response.json(String(url).includes('harnesses/auth') ? { harnesses: [{ id: 'claude', canLogin: true, ...entry }], cached: true } : { models: [] })));
    const host = document.createElement('div');
    document.body.append(host);
    mountPrograms(host, options);
    await vi.waitFor(() => expect(host.querySelector('[data-program-row="claude"] .pv-toggle')).not.toBeNull());
    host.querySelector('[data-program-row="claude"] .pv-toggle').click();
    return host.querySelector('[data-program-row="claude"] .pv-panel');
  };
  const texts = (panel, selector) => [...panel.querySelectorAll(selector)].map(node => node.textContent);

  it('offers account and API key alike, without a main button or a warning', async () => {
    for (const [entry, options] of [[{ state: 'login' }, {}], [{ state: 'login' }, { compact: true }], [{ state: 'login', reason: 'expired', via: 'token' }, {}]]) {
      const panel = await open(entry, options);
      expect(texts(panel, 'button b')).toEqual(['Konto', 'API-Schlüssel']);
      expect(new Set([...panel.querySelectorAll('button')].map(button => button.className))).toEqual(new Set(['pv-way']));
      expect(panel.children).toHaveLength(1); // the two ways and nothing else
      document.body.replaceChildren();
    }
  });
  it('a token of an older version can be replaced by a new sign-in or signed out', async () => {
    const panel = await open({ state: 'ok', via: 'token', account: { method: 'token' }, keySet: false }, {});
    expect(texts(panel, '.pv-actions button')).toEqual(['Neu anmelden', 'Abmelden']);
    expect(panel.querySelector('[data-login]')).not.toBeNull();
  });
  it('a sign-in with a fixed end shows it, one without a date shows nothing', async () => {
    const until = async expiresAt => [...(await open({ state: 'ok', account: { method: 'claude', email: 'a@example.test' }, expiresAt }, {})).textContent.matchAll(/Gültig bis\s*([\d.]+)/g)].map(hit => hit[1]);
    expect(await until('2027-01-21T12:00:00.000Z')).toEqual(['21.01.2027']);
    expect(await until(null)).toEqual([]);
  });
  it('without a sign-in on the server (SSH) a stored token can still be removed', async () => {
    const panel = await open({ state: 'ok', via: 'token', canLogin: false, account: { method: 'token' }, keySet: false }, {});
    expect(texts(panel, '.pv-actions button')).toEqual(['Abmelden']);
  });
});

// Google's own guide: the program ignores a Gemini key unless its settings name the provider, which OrbitBot does not write.
describe('Antigravity without a key of its own', () => {
  afterEach(() => { vi.unstubAllGlobals(); document.body.replaceChildren(); });
  const open = async entry => {
    store.set({ serverState: { harnesses: ['antigravity'], defaultHarness: 'antigravity' } });
    vi.stubGlobal('fetch', vi.fn(async url => Response.json(String(url).includes('harnesses/auth') ? { harnesses: [{ id: 'antigravity', canLogin: true, ...entry }], cached: true } : { models: [] })));
    const host = document.createElement('div');
    document.body.append(host);
    mountPrograms(host);
    await vi.waitFor(() => expect(host.querySelector('[data-program-row="antigravity"] .pv-toggle')).not.toBeNull());
    host.querySelector('[data-program-row="antigravity"] .pv-toggle').click();
    return host.querySelector('[data-program-row="antigravity"] .pv-panel');
  };
  it('offers the sign-in only', async () => {
    const panel = await open({ state: 'login' });
    expect(panel.querySelector('[data-login]')).not.toBeNull();
    expect(panel.querySelector('[data-key-edit], [data-key-form]')).toBeNull();
  });
  it('a key an older version saved can be removed, not changed', async () => {
    for (const entry of [{ state: 'ok', via: 'key', keySet: true }, { state: 'login', keySet: true, keyInvalid: true }]) {
      const panel = await open(entry);
      expect(panel.querySelector('[data-key-delete]')).not.toBeNull();
      expect(panel.querySelector('[data-key-edit], [data-key-form]')).toBeNull();
      document.body.replaceChildren();
    }
  });
});
