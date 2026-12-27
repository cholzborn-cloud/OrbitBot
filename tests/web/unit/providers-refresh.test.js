// Settings → Programme (providers.js mountPrograms): when a newer live check replaces the one of "Erneut prüfen", the
// button's line judges the newest answer, not the state from before, and the program just signed in to still decides
// where a waiting first Orbi moves (Nutzertest step 8, bundles "suche-routinen" and "r6-server-routinen").
import { afterEach, describe, expect, it, vi } from 'vitest';
import { store } from '../../../crates/server/assets/core/app.js';
import { mountPrograms } from '../../../crates/server/assets/providers.js';

const held = { id: 'antigravity', state: 'login', reason: 'verify', canLogin: true };
const ready = { id: 'antigravity', state: 'ok', canLogin: true };
const answer = entry => new Response(JSON.stringify({ harnesses: [entry] }), { headers: { 'content-type': 'application/json' } });

afterEach(() => { vi.unstubAllGlobals(); document.body.replaceChildren(); localStorage.removeItem('orbit.firstSignIn.v1'); });

describe('mountPrograms refresh', () => {
  it('"Erneut prüfen" waits for a newer check that replaced its own and judges that answer', async () => {
    store.set({ serverState: { harnesses: ['antigravity'], defaultHarness: 'antigravity' } });
    const live = [];
    vi.stubGlobal('fetch', vi.fn(url => {
      if (String(url).includes('harnesses/auth?known=1')) return Promise.resolve(new Response(JSON.stringify({ harnesses: [], cached: false })));
      if (String(url).includes('harnesses/auth')) return new Promise(resolve => live.push(resolve));
      return Promise.resolve(new Response('{}'));
    }));
    const host = document.createElement('div');
    document.body.append(host);
    const programs = mountPrograms(host);
    await vi.waitFor(() => expect(live).toHaveLength(1));
    live[0](answer(held));
    const row = () => host.querySelector('[data-program-row="antigravity"]');
    await vi.waitFor(() => expect(row()).not.toBeNull());
    row().querySelector('.pv-toggle').click();
    await vi.waitFor(() => expect(row().querySelector('[data-recheck]')).not.toBeNull());
    row().querySelector('[data-recheck]').click(); // check 2
    await vi.waitFor(() => expect(live).toHaveLength(2));
    const newer = programs.refresh(); // check 3, e.g. after a sign-out of another program
    await vi.waitFor(() => expect(live).toHaveLength(3));
    live[1](answer(ready)); // the old answer of check 2 no longer counts
    await new Promise(resolve => setTimeout(resolve, 50));
    live[2](answer(ready));
    await newer;
    await vi.waitFor(() => expect(row().querySelector('.pv-note')?.textContent).toBe('Antigravity ist bereit.'));
  });
  it('a waiting first Orbi moves to the program just signed in to, also when a newer check replaced that check', async () => {
    store.set({ serverState: { harnesses: ['claude', 'codex', 'antigravity'], defaultHarness: 'claude' } });
    localStorage.setItem('orbit.firstSignIn.v1', 'b1');
    const live = [], patches = [];
    const both = { harnesses: [{ id: 'claude', state: 'ok' }, { id: 'codex', state: 'ok' }, { id: 'antigravity', state: 'login', canLogin: true }] };
    vi.stubGlobal('fetch', vi.fn((url, options = {}) => {
      const path = String(url);
      if (path.includes('harnesses/auth?known=1')) return Promise.resolve(new Response(JSON.stringify({ harnesses: [], cached: false })));
      if (path.includes('harnesses/auth')) return new Promise(resolve => live.push(resolve));
      if (path.endsWith('/api/bots') && (options.method || 'GET') === 'GET') return Promise.resolve(new Response(JSON.stringify([{ id: 'b1', name: 'Kai', harness: 'antigravity', version: 1 }])));
      if (path.endsWith('/api/bots/b1') && options.method === 'PATCH') {
        const body = JSON.parse(options.body);
        patches.push(body);
        return Promise.resolve(new Response(JSON.stringify({ id: 'b1', name: 'Kai', harness: body.harness, version: 2 })));
      }
      return Promise.resolve(new Response('{}'));
    }));
    const host = document.createElement('div');
    document.body.append(host);
    const programs = mountPrograms(host);
    await vi.waitFor(() => expect(live).toHaveLength(1));
    const signedIn = programs.refresh('codex'); // after the sign-in to Codex
    await vi.waitFor(() => expect(live).toHaveLength(2));
    const newer = programs.refresh(); // a newer check without a program, e.g. "Erneut prüfen" elsewhere
    await vi.waitFor(() => expect(live).toHaveLength(3));
    live[0](new Response(JSON.stringify(both)));
    live[1](new Response(JSON.stringify(both))); // replaced: nothing acts on it
    await new Promise(resolve => setTimeout(resolve, 50));
    expect(patches).toEqual([]);
    live[2](new Response(JSON.stringify(both)));
    await Promise.all([signedIn, newer]);
    expect(patches).toEqual([{ harness: 'codex', version: 1 }]);
    expect(localStorage.getItem('orbit.firstSignIn.v1')).toBeNull();
  });
});

describe('a check that does not get through', () => {
  const setup = (answers, options = {}) => {
    store.set({ serverState: { harnesses: ['claude', 'codex'], defaultHarness: 'claude' } });
    vi.stubGlobal('fetch', vi.fn(async url => {
      if (String(url).includes('harnesses/auth?known=1')) return new Response(JSON.stringify({ harnesses: [], cached: false }));
      if (String(url).includes('harnesses/auth')) { const next = answers.shift(); if (!next) throw new TypeError('Failed to fetch'); return new Response(JSON.stringify({ harnesses: next })); }
      return new Response('{}');
    }));
    const host = document.createElement('div');
    document.body.append(host);
    return { host, programs: mountPrograms(host, options) };
  };
  const both = [{ id: 'claude', state: 'ok' }, { id: 'codex', state: 'ok' }];

  it('keeps the rows as they were, says so, and tells the setup nothing', async () => {
    const onChange = vi.fn(), { host, programs } = setup([both, null, both], { onChange });
    await vi.waitFor(() => expect(host.querySelectorAll('[data-program-row]').length).toBeGreaterThan(1));
    const claude = () => host.querySelector('[data-program-row="claude"]').textContent;
    expect(claude()).toContain('Angemeldet');
    await programs.refresh();
    expect(claude()).toContain('Angemeldet');
    expect(host.textContent).not.toContain('Fehlende Programme');
    expect(host.querySelector('[role="alert"]').textContent).toContain('nicht prüfen');
    expect(onChange).toHaveBeenCalledTimes(1);
    host.querySelector('[data-action="check-again"]').click();
    await vi.waitFor(() => expect(onChange).toHaveBeenCalledTimes(2));
    expect(host.querySelector('[role="alert"]')).toBeNull();
  });

  it('a first check that fails offers another try instead of a ring that never ends', async () => {
    const { host } = setup([null, both]);
    await vi.waitFor(() => expect(host.querySelector('[data-action="check-again"]')).not.toBeNull());
    expect(host.querySelector('.st-programs').hidden).toBe(true);
    host.querySelector('[data-action="check-again"]').click();
    await vi.waitFor(() => expect(host.querySelector('[data-program-row="codex"]')?.textContent).toContain('Angemeldet'));
  });
});
