import { afterEach, expect, it, vi } from 'vitest';
import { api, putBot, reloadState, store } from '../../../crates/server/assets/core/app.js';
import { loadChatMissions, missionsOf } from '../../../crates/server/assets/core/missions.js';
import { openInstall, openLogin } from '../../../crates/server/assets/login.js';

// Resolve the body on the microtask queue too, so advancing the clock also completes a read.
const reply = value => ({ ok: true, status: 200, json: async () => value });
const dialog = selector => document.querySelector(`.modal:not([inert]) .lg-dialog ${selector}`);

afterEach(() => {
  dialog('[data-close]')?.click();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it('rejects malformed JSON even on success, preserves HTTP errors and permits an explicit empty response', async () => {
  vi.stubGlobal('fetch', vi.fn().mockResolvedValueOnce(new Response('<html>'))
    .mockResolvedValueOnce(new Response('not JSON', { status: 502 }))
    .mockResolvedValueOnce(new Response(null, { status: 204 })));
  await expect(api('state', 'GET', undefined, true)).rejects.toMatchObject({ code: 'invalid_json' });
  await expect(api('state', 'GET', undefined, true)).rejects.toMatchObject({ status: 502 });
  await expect(api('example', 'DELETE')).resolves.toEqual({});
});

it('aborts an unresponsive read and reports a timeout', async () => {
  vi.useFakeTimers();
  vi.stubGlobal('fetch', vi.fn((_url, { signal }) => new Promise((_, reject) => {
    signal.addEventListener('abort', () => reject(signal.reason));
  })));
  const result = expect(api('state', 'GET', undefined, true)).rejects.toMatchObject({ code: 'timeout' });
  await vi.advanceTimersByTimeAsync(60_000);
  await result;
});

it('closing during installation startup never starts a status loop', async () => {
  vi.useFakeTimers();
  let finish;
  vi.stubGlobal('fetch', vi.fn(() => new Promise(resolve => { finish = resolve; })));
  const result = openInstall();
  dialog('[data-close]').click();
  finish(reply({ id: 'install' }));
  await expect(result).resolves.toBe(false);
  await vi.advanceTimersByTimeAsync(7000);
  expect(fetch).toHaveBeenCalledTimes(1);
});

it('a slow status read never overlaps, repeated errors stop with a visible message', async () => {
  vi.useFakeTimers();
  let finish;
  vi.stubGlobal('fetch', vi.fn().mockResolvedValueOnce(reply({ id: 'install' }))
    .mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }))
    .mockRejectedValue(new Error('offline')));
  openInstall();
  await vi.advanceTimersByTimeAsync(6000);
  expect(fetch).toHaveBeenCalledTimes(2);
  finish(reply({ status: 'running' }));
  await vi.advanceTimersByTimeAsync(20_000); // a new Wi-Fi or a tunnel that connects again: the job goes on, so does the dialog
  expect(dialog('.dialog-error').hidden).toBe(true);
  await vi.advanceTimersByTimeAsync(60_000);
  expect(dialog('.dialog-error').hidden).toBe(false);
  const reads = fetch.mock.calls.length;
  await vi.advanceTimersByTimeAsync(20_000);
  expect(fetch).toHaveBeenCalledTimes(reads);
  expect(dialog('.lg-progress').hidden).toBe(true);
});

it('a failed sign-in stops reading status and keeps the error', async () => {
  vi.useFakeTimers();
  vi.stubGlobal('fetch', vi.fn().mockResolvedValueOnce(reply({ id: 'fake' }))
    .mockResolvedValueOnce(reply({ status: 'failed' })));
  openLogin('claude');
  await vi.advanceTimersByTimeAsync(12_000);
  expect(fetch).toHaveBeenCalledTimes(2);
  expect(dialog('.dialog-error:not([data-copy-error])').hidden).toBe(false);
});

it('a delayed reload cannot undo a newer status or restore a deleted chat', async () => {
  const bot = { id: 'active', working: false };
  store.set({ current: bot, currentType: 'bot', bots: [bot], groups: [{ id: 'gone' }] });
  vi.stubGlobal('fetch', vi.fn().mockResolvedValueOnce(reply({ bots: [bot, { id: 'new' }] }))
    .mockResolvedValueOnce(reply([{ id: 'gone' }])));
  const loading = reloadState();
  putBot({ id: 'active', working: true });
  store.set({ groups: [] });
  await loading;
  expect(store.get().current.working).toBe(true);
  expect(store.get().bots.map(item => item.id)).toEqual(['active', 'new']);
  expect(store.get().groups).toEqual([]);
});

it('a live chat reuses its snapshot, retries a failure and ignores responses from before a resync', async () => {
  store.set({ connected: true, current: { id: 'test' }, currentType: 'bot' });
  let late;
  vi.stubGlobal('fetch', vi.fn().mockRejectedValueOnce(new Error('offline'))
    .mockImplementationOnce(() => new Promise(resolve => { late = resolve; }))
    .mockResolvedValueOnce(Response.json([{ id: 700, serverNow: 100, chatKey: 'bot:test' }])));
  await loadChatMissions('bot:test');
  const first = loadChatMissions('bot:test');
  window.dispatchEvent(new CustomEvent('orbit:resync'));
  await loadChatMissions('bot:test');
  late(Response.json([{ id: 701, serverNow: 90, chatKey: 'bot:test' }]));
  await first;
  expect(missionsOf('bot:test').some(view => view.id === 701)).toBe(false);
  expect(await loadChatMissions('bot:test')).toMatchObject([{ id: 700 }]);
  expect(fetch).toHaveBeenCalledTimes(3);
});
