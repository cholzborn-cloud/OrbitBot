import { afterEach, expect, it, vi } from 'vitest';
import { dictationSource, refreshMacDictation } from '../../../crates/server/assets/core/dictation.js';

afterEach(() => { vi.useRealTimers(); delete window.__TAURI__; });

it('while a model loads the Mac app is asked until it is ready, and only then', async () => {
  vi.useFakeTimers();
  let asked = 0, model = { id: 'parakeet-ultra', state: 'absent', loaded: 0 };
  const invoke = async () => { asked++; return { supported: true, state: model.state === 'ready' ? 'ready' : 'absent', models: [{ ...model }] }; };
  window.__TAURI__ = { core: { invoke } };
  let told = 0;
  const count = () => { told++; };
  window.addEventListener('orbit:dictation', count);
  try {
    await refreshMacDictation();
    await vi.advanceTimersByTimeAsync(30_000);
    expect(asked).toBe(1); // nothing loads: nobody asks again
    model = { ...model, state: 'loading' };
    await Promise.all([refreshMacDictation(), refreshMacDictation()]); // two callers, one clock
    expect([asked, dictationSource(false)]).toEqual([3, null]);
    told = 0;
    model.loaded = 5e6;
    await vi.advanceTimersByTimeAsync(3000);
    expect([asked, told]).toEqual([4, 0]); // more megabytes are no news for the chat
    model.state = 'checking';
    await vi.advanceTimersByTimeAsync(3000);
    model.state = 'ready';
    await vi.advanceTimersByTimeAsync(3000);
    expect([asked, told, dictationSource(false)]).toEqual([6, 2, 'mac']);
    await vi.advanceTimersByTimeAsync(30_000);
    expect(asked).toBe(6);
  } finally { window.removeEventListener('orbit:dictation', count); }
});

it('Apple\'s setup is followed to its end too', async () => {
  vi.useFakeTimers();
  let asked = 0, state = 'installing';
  window.__TAURI__ = { core: { invoke: async () => { asked++; return { supported: true, state, models: [] }; } } };
  await refreshMacDictation();
  expect(dictationSource(false)).toBe(null);
  state = 'ready';
  await vi.advanceTimersByTimeAsync(3000);
  expect([asked, dictationSource(false)]).toEqual([2, 'mac']);
  await vi.advanceTimersByTimeAsync(30_000);
  expect(asked).toBe(2);
});
