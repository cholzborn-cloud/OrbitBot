import { expect, it, vi } from 'vitest';
import { inEnglish } from './language.js';

// The two equal ways to sign in to Claude Code (ADR 37) in English. Its own file: the language is read once at load.
it('the Claude Code panel offers account and API key in English', async () => {
  const [{ store }, { mountPrograms }] = await inEnglish(async () => [await import('../../../crates/server/assets/core/app.js'), await import('../../../crates/server/assets/providers.js')]);
  store.set({ serverState: { harnesses: ['claude'], defaultHarness: 'claude' } });
  vi.stubGlobal('fetch', vi.fn(async () => Response.json({ harnesses: [{ id: 'claude', state: 'login', canLogin: true }], cached: true })));
  const host = document.createElement('div');
  document.body.append(host);
  mountPrograms(host);
  await vi.waitFor(() => expect(host.querySelector('[data-program-row="claude"] .pv-toggle')).not.toBeNull());
  host.querySelector('[data-program-row="claude"] .pv-toggle').click();
  expect([...host.querySelectorAll('.pv-way')].map(way => way.textContent)).toEqual(['AccountSign in with your Claude account in your browser.', 'API keyPaste a key from the Anthropic Console.']);
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});
