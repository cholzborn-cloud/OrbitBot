import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { startEvents, store } from '../../../crates/server/assets/core/app.js';
import { chatKeyOf, loadChatMissions, missionsOf, onMissions } from '../../../crates/server/assets/core/missions.js';
import fixture from '../fixtures/missions.json';

const json = value => new Response(JSON.stringify(value), { status: 200, headers: { 'content-type': 'application/json' } });
let stream;
const live = (mission, changed = null) => stream.onmessage({ data: JSON.stringify({ type: 'mission', mission, changed }), lastEventId: '1' });
const at = (view, serverNow, extra = {}) => ({ ...view, serverNow, ...extra });
const CHATS = ['bot:ava', 'bot:bea', 'group:team'];
const missionById = id => CHATS.flatMap(missionsOf).find(view => view.id === Number(id));

beforeAll(() => {
  vi.stubGlobal('EventSource', class { constructor() { stream = this; } });
  vi.stubGlobal('fetch', vi.fn(async () => json([])));
  startEvents();
});
afterEach(() => { vi.mocked(fetch).mockClear(); });

describe('core/missions.js', () => {
  it('keys a chat like the server does', () => {
    expect(chatKeyOf('bot', 'ava')).toBe('bot:ava');
    expect(chatKeyOf('group', 'team')).toBe('group:team');
  });

  it('a live event is stored and announced with its status change', () => {
    const heard = vi.fn();
    const off = onMissions(heard);
    const change = { from: 'running', to: 'waiting_user' };
    live(fixture.waitingUser, change);
    expect(heard).toHaveBeenCalledWith(fixture.waitingUser, change, fixture.waitingUser.lastEventId);
    expect(missionById(12)).toEqual(fixture.waitingUser);
    expect(missionById('12')).toEqual(fixture.waitingUser);
    off();
    live(fixture.waitingUser);
    expect(heard).toHaveBeenCalledTimes(1); // unsubscribed
  });

  it('the same event twice changes nothing; a late older snapshot does not overwrite a newer one', () => {
    live(fixture.running);
    live(fixture.running);
    expect(missionsOf('bot:ava').filter(view => view.id === 11)).toHaveLength(1);
    live(at(fixture.running, fixture.running.serverNow + 5000, { updatedAt: 99 }));
    live(fixture.running); // older serverNow
    expect(missionById(11).updatedAt).toBe(99);
  });

  it('missionsOf lists one chat oldest first', () => {
    [fixture.done, fixture.failed, fixture.minimal].forEach(view => live(view));
    expect(missionsOf('bot:ava').map(view => view.id)).toEqual([11, 12, 13, 15]);
    expect(missionsOf('group:team').map(view => view.id)).toEqual([14]);
    expect(missionsOf('bot:nobody')).toEqual([]);
  });

  it('loads a chat once through the route and announces what arrives without a status change', async () => {
    vi.mocked(fetch).mockImplementation(async () => json([at(fixture.running, 4_000_000_000_000, { id: 40, chatKey: 'bot:bea' })]));
    const heard = vi.fn();
    const off = onMissions(heard);
    const list = await Promise.all([loadChatMissions('bot:bea'), loadChatMissions('bot:bea')]);
    off();
    expect(fetch).toHaveBeenCalledTimes(1); // two callers share one request
    expect(String(vi.mocked(fetch).mock.calls[0][0])).toBe('/api/missions?chat=bot%3Abea&limit=50');
    expect(list[0].map(view => view.id)).toEqual([40]);
    expect(heard.mock.calls[0][1]).toBeNull();
  });

  it('a failed fetch keeps the store and says so while connected', async () => {
    vi.mocked(fetch).mockImplementation(async () => { throw new Error('offline'); });
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => {});
    store.set({ connected: true });
    await expect(loadChatMissions('bot:x')).resolves.toEqual([]); // no crash, the store keeps what it had
    expect(document.querySelector('#toast')?.textContent).toContain('Aufträge');
    store.set({ connected: false });
    warn.mockRestore();
  });

  it('a resync drops everything and fetches again only the open chat', async () => {
    vi.mocked(fetch).mockImplementation(async url => json(String(url).includes('bot%3Abea') ? [at(fixture.running, 4_000_000_000_001, { id: 41, chatKey: 'bot:bea' })] : []));
    await loadChatMissions('bot:bea');
    await loadChatMissions('group:team');
    expect(missionById(41)).toBeTruthy();
    vi.mocked(fetch).mockClear();
    store.set({ current: { id: 'bea' }, currentType: 'bot' });
    window.dispatchEvent(new CustomEvent('orbit:resync'));
    expect(missionById(11)).toBeUndefined();
    await vi.waitFor(() => expect(missionById(41)).toBeTruthy());
    expect(missionById(12)).toBeUndefined(); // nobody asked for that chat again
    expect(vi.mocked(fetch).mock.calls.map(call => String(call[0]))).toEqual(['/api/missions?chat=bot%3Abea&limit=50']); // not group:team
    store.set({ current: null });
  });
});
