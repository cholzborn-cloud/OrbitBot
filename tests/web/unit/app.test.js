import { afterEach, describe, expect, it, vi } from 'vitest';
import { BACKGROUND_STREAM_MS, REOPEN_MAX_MS, REOPEN_MIN_MS, RESYNC_RETRY_MS, RAIL, STREAM_SILENCE_MS, api, failure, copyButton, resync, router, startEvents, stopEvents, store, readCurrent } from '../../../crates/server/assets/core/app.js';
import { HARNESS_LABELS, HARNESS_ORDER, NEVER_ALLOW, approvalMode, approvalModeItems, canAlwaysAllow } from '../../../crates/server/assets/core/models.js';

const json = value => new Response(JSON.stringify(value), { status: 200, headers: { 'content-type': 'application/json' } });

// A real server has a language once it was set up; without one the page would save its own (one PUT /api/settings,
// once per page), and a test that counts calls would depend on which test ran first.
function fakeServer(bots = [{ id: 'b1', name: 'Nova' }]) {
  const calls = [];
  vi.stubGlobal('fetch', vi.fn(async (url, init = {}) => {
    const path = String(url), method = init.method || 'GET';
    calls.push(method === 'GET' ? path : `${method} ${path}`);
    return path.endsWith('/state') ? json({ bots }) : path.endsWith('/settings') ? json({ language: 'de' }) : path.endsWith('/read') ? json({}) : json([]);
  }));
  return calls;
}

afterEach(() => { vi.unstubAllGlobals(); vi.useRealTimers(); });

describe('panel width limits', () => {
  it('the panel limits stay inside what the server accepts (sidebar.width 260..440, the sidebar itself from 280; panelWidth 300..520)', () => {
    expect([RAIL.links.min, RAIL.links.max]).toEqual([280, 440]);
    expect([RAIL.right.min, RAIL.right.max]).toEqual([300, 520]);
  });
});

describe('soft resync (A2, A11, WJ-02, WJ-05)', () => {
  it('reloads Orbis and groups, tells the screens, and does not reload the page', async () => {
    const calls = fakeServer();
    const heard = vi.fn();
    window.addEventListener('orbit:resync', heard);
    await resync();
    window.removeEventListener('orbit:resync', heard);
    expect(calls.sort()).toEqual(['/api/groups', '/api/settings', '/api/state']); // settings too: pins and theme may have changed
    expect(heard).toHaveBeenCalledTimes(1);
    expect(store.get().bots.map(bot => bot.id)).toEqual(['b1']);
  });

  it('a resync refreshes the open chat and leaves a deleted one', async () => {
    fakeServer();
    store.set({ bots: [{ id: 'b1', name: 'old' }, { id: 'gone' }], current: { id: 'b1', name: 'old' }, currentType: 'bot' });
    await resync();
    expect(store.get().current.name).toBe('Nova'); // not the stale copy
    store.set({ current: { id: 'gone' }, currentType: 'bot' });
    await resync();
    expect(store.get().current.id).toBe('b1'); // the deleted Orbi does not stay open
  });

  it('two resyncs at once share one reload', async () => {
    const calls = fakeServer();
    await Promise.all([resync(), resync()]);
    expect(calls).toHaveLength(3);
  });

  it('a resync whose read failed runs again by itself, until it worked', async () => {
    fakeServer();
    const good = globalThis.fetch;
    vi.stubGlobal('EventSource', class { close() {} });
    startEvents();
    await resync();
    let states = 0;
    vi.stubGlobal('fetch', vi.fn(async (url, init) => (String(url).endsWith('/state') && ++states === 1 ? new Response('{}', { status: 503 }) : good(url, init))));
    vi.useFakeTimers();
    await resync();
    expect(states).toBe(1);
    await vi.advanceTimersByTimeAsync(RESYNC_RETRY_MS + 10);
    expect(states).toBe(2);
    await vi.advanceTimersByTimeAsync(REOPEN_MAX_MS);
    stopEvents();
    expect(states).toBe(2);
    document.querySelector('#toast')?.remove(); // the first failure is said
  });

  it('the first open resyncs; a reconnect resyncs until an event id was seen, then relies on the server replay', async () => {
    const calls = fakeServer();
    let stream;
    vi.stubGlobal('EventSource', class { constructor() { stream = this; } });
    startEvents();
    stream.onopen();
    await resync(); // waits for the reload that onopen started
    expect(calls.length).toBe(3);
    expect(store.get().connected).toBe(true);
    stream.onerror();
    expect(store.get().connected).toBe(false);
    stream.onopen(); // no event id seen yet: the browser sends no Last-Event-ID, so the page resyncs itself
    await resync();
    expect(calls.length).toBe(6);
    stream.onmessage({ data: JSON.stringify({ type: 'ping' }), lastEventId: '7' });
    stream.onerror();
    stream.onopen(); // reconnect with Last-Event-ID: the server replays; no reload of ours
    expect(store.get().connected).toBe(true);
    expect(calls.length).toBe(6);
    stream.onmessage({ data: JSON.stringify({ type: 'resync' }) }); // the server could not replay
    await resync();
    expect(calls.length).toBe(9); // still here: a page reload would have ended this test page
  });

  it('a stream the browser closed for good (server restart) is opened again, later each time, and resyncs', async () => {
    const calls = fakeServer(), streams = [];
    vi.stubGlobal('EventSource', class { constructor() { this.readyState = 0; this.close = vi.fn(() => { this.readyState = 2; }); streams.push(this); } });
    stopEvents();
    startEvents();
    streams[0].readyState = 1;
    streams[0].onopen();
    await resync(); // the first open's resync, finished before the clock is faked
    vi.useFakeTimers();
    streams[0].onmessage({ data: JSON.stringify({ type: 'ping' }), lastEventId: '3' });
    streams[0].readyState = 0;
    streams[0].onerror(); // a drop the browser retries itself: no second stream
    vi.advanceTimersByTime(REOPEN_MAX_MS);
    expect(streams).toHaveLength(1);
    streams[0].readyState = 2;
    streams[0].onerror(); // the retry got no stream back: the browser gave up
    expect(store.get().connected).toBe(false);
    vi.advanceTimersByTime(REOPEN_MIN_MS - 1);
    expect(streams).toHaveLength(1);
    vi.advanceTimersByTime(1);
    expect(streams).toHaveLength(2);
    expect(streams[0].close).toHaveBeenCalled();
    streams[1].readyState = 2;
    streams[1].onerror(); // the server is still down: the next try waits twice as long
    vi.advanceTimersByTime(REOPEN_MIN_MS * 2 - 1);
    expect(streams).toHaveLength(2);
    vi.advanceTimersByTime(1);
    expect(streams).toHaveLength(3);
    vi.useRealTimers();
    const before = calls.length;
    streams[2].readyState = 1;
    streams[2].onopen(); // a new stream has no Last-Event-ID: one soft resync brings what was sent meanwhile
    await resync();
    expect(calls.length - before).toBe(3);
    expect(store.get().connected).toBe(true);
    stopEvents();
  });

  it('a stream that brings nothing, not even a ping, is closed and opened again; it resyncs (r7: half-open after a restart)', async () => {
    const calls = fakeServer(), streams = [];
    vi.stubGlobal('EventSource', class {
      constructor() { this.readyState = 0; this.listeners = {}; this.close = vi.fn(() => { this.readyState = 2; }); streams.push(this); }
      addEventListener(type, listener) { this.listeners[type] = listener; }
    });
    stopEvents();
    vi.useFakeTimers();
    startEvents();
    streams[0].readyState = 1;
    streams[0].onopen();
    expect(STREAM_SILENCE_MS).toBeGreaterThan(30_000); // twice the server's ping interval (15 s) and some
    vi.advanceTimersByTime(STREAM_SILENCE_MS - 1);
    streams[0].listeners.ping({ data: '{}' }); // the server's keep-alive: the stream lives
    vi.advanceTimersByTime(STREAM_SILENCE_MS - 1);
    streams[0].onmessage({ data: JSON.stringify({ type: 'status' }), lastEventId: '7' }); // so does an event
    vi.advanceTimersByTime(STREAM_SILENCE_MS - 1);
    expect(streams).toHaveLength(1);
    expect(streams[0].close).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1); // a whole STREAM_SILENCE_MS without a byte: the stream is dead though the browser calls it open
    expect(streams[0].close).toHaveBeenCalledTimes(1);
    expect(streams).toHaveLength(2);
    expect(store.get().connected).toBe(false);
    vi.useRealTimers();
    await resync(); // the first open's resync
    const before = calls.length;
    streams[1].readyState = 1;
    streams[1].onopen(); // the new stream resyncs, so the answer sent meanwhile shows without a reload
    await resync();
    expect(calls.length - before).toBe(3);
    expect(store.get().connected).toBe(true);
    stopEvents();
  });

  it('a stream stopped on purpose is not opened again by a late error', () => {
    const streams = [];
    vi.stubGlobal('EventSource', class { constructor() { this.readyState = 0; this.close = vi.fn(); streams.push(this); } });
    stopEvents();
    vi.useFakeTimers();
    startEvents();
    streams[0].readyState = 2;
    streams[0].onerror();
    stopEvents(); // e.g. a tab sent to the background
    vi.advanceTimersByTime(REOPEN_MAX_MS);
    expect(streams).toHaveLength(1);
  });
});

describe('the open chat counts as read (app-2, ungelesen-2)', () => {
  const visible = () => Object.defineProperty(document, 'hidden', { configurable: true, get: () => false });
  afterEach(() => { delete document.hidden; stopEvents(); store.set({ bots: [], current: null, currentType: 'bot' }); });

  it('a resync that brings unread messages for the open, visible chat marks them read', async () => {
    const calls = fakeServer([{ id: 'b1', name: 'Nova', unread: 2 }, { id: 'b2', name: 'Kai', unread: 1 }]);
    visible();
    store.set({ bots: [{ id: 'b1', name: 'Nova' }, { id: 'b2', name: 'Kai' }], current: { id: 'b1', name: 'Nova' }, currentType: 'bot' });
    await resync();
    expect(calls).toContain('POST /api/bots/b1/read');
    expect(calls).not.toContain('POST /api/bots/b2/read'); // only the chat on screen
    expect(store.get().bots.map(bot => bot.unread)).toEqual([0, 1]);
    expect(store.get().current.unread).toBe(0);
  });

  it('the store never shows the open chat with the old count: one update, already read (rf-app-stream-r-2)', async () => {
    fakeServer([{ id: 'b1', name: 'Nova', unread: 3 }]);
    visible();
    store.set({ bots: [{ id: 'b1', name: 'Nova' }], current: { id: 'b1', name: 'Nova' }, currentType: 'bot' });
    const seen = [];
    const stop = store.subscribe(state => seen.push([state.bots[0]?.unread, state.current?.unread, state.serverState?.bots?.[0]?.unread]));
    try { await resync(); } finally { stop(); }
    expect(seen.filter(([bot, current]) => bot || current)).toEqual([]);
    expect(seen[0]).toEqual([0, 0, 0]);
  });

  it('a resync in an open group chat marks the group read, and a group event with a count does too', async () => {
    const calls = [];
    vi.stubGlobal('fetch', vi.fn(async (url, init = {}) => {
      const path = String(url), method = init.method || 'GET';
      calls.push(method === 'GET' ? path : `${method} ${path}`);
      if (path.endsWith('/groups')) return json([{ id: 'g1', name: 'Team', unread: 2 }, { id: 'g2', name: 'Andere', unread: 1 }]);
      return path.endsWith('/state') ? json({ bots: [] }) : path.endsWith('/settings') ? json({ language: 'de' }) : json({});
    }));
    visible();
    store.set({ bots: [], groups: [{ id: 'g1', name: 'Team' }, { id: 'g2', name: 'Andere' }], current: { id: 'g1', name: 'Team' }, currentType: 'group' });
    await resync();
    expect(calls).toContain('POST /api/groups/g1/read');
    expect(calls).not.toContain('POST /api/groups/g2/read');
    expect(store.get().groups.map(group => group.unread)).toEqual([0, 1]);
    expect(store.get().current.unread).toBe(0);
    let stream;
    vi.stubGlobal('EventSource', class { constructor() { stream = this; } });
    stopEvents();
    startEvents();
    calls.length = 0;
    stream.onmessage({ data: JSON.stringify({ type: 'group', group: { id: 'g1', name: 'Team', unread: 4 } }), lastEventId: '1' });
    expect(calls).toEqual(['POST /api/groups/g1/read']);
    expect(store.get().groups[0].unread).toBe(0);
    store.set({ groups: [] });
  });

  it('a hidden tab keeps them unread until it is shown', async () => {
    const calls = fakeServer([{ id: 'b1', name: 'Nova', unread: 2 }]);
    Object.defineProperty(document, 'hidden', { configurable: true, get: () => true });
    store.set({ bots: [{ id: 'b1', name: 'Nova' }], current: { id: 'b1', name: 'Nova' }, currentType: 'bot' });
    await resync();
    expect(calls.filter(call => call.startsWith('POST'))).toEqual([]);
    expect(store.get().bots[0].unread).toBe(2);
  });

  it('a bot event with an unread count for the open chat marks it read', () => {
    const calls = fakeServer();
    let stream;
    vi.stubGlobal('EventSource', class { constructor() { stream = this; } });
    visible();
    stopEvents();
    startEvents();
    store.set({ bots: [{ id: 'b1', name: 'Nova' }], current: { id: 'b1', name: 'Nova' }, currentType: 'bot' });
    stream.onmessage({ data: JSON.stringify({ type: 'bot', bot: { id: 'b1', name: 'Nova', unread: 3 } }), lastEventId: '1' });
    expect(calls).toContain('POST /api/bots/b1/read');
    expect(store.get().bots[0].unread).toBe(0);
  });
});

describe('live stream of a background tab (W14: six tabs fill the browser\'s connections to the server)', () => {
  const hide = hidden => {
    Object.defineProperty(document, 'hidden', { configurable: true, get: () => hidden });
    document.dispatchEvent(new Event('visibilitychange'));
  };
  afterEach(() => { delete document.hidden; stopEvents(); });

  it('a tab in the background lets its stream go, and opens it again with a resync once it is shown', async () => {
    const calls = fakeServer(), streams = [];
    vi.stubGlobal('EventSource', class { constructor(url) { this.url = url; this.close = vi.fn(); streams.push(this); } });
    stopEvents();
    startEvents();
    vi.useFakeTimers();
    hide(true);
    vi.advanceTimersByTime(BACKGROUND_STREAM_MS - 1);
    expect(streams[0].close).not.toHaveBeenCalled(); // a short look at another tab keeps the stream
    vi.advanceTimersByTime(1);
    expect(streams[0].close).toHaveBeenCalledTimes(1);
    hide(false);
    expect(streams).toHaveLength(2);
    expect(streams[1].url).toMatch(/^\/api\/events(\?after=\d+)?$/); // asks for what it missed once an event id was seen
    vi.useRealTimers();
    streams[1].onopen(); // what the tab missed also comes with one soft resync
    await resync();
    expect(calls.sort()).toEqual(['/api/groups', '/api/settings', '/api/state']);
  });

  it('a tab opened in the background (hidden from the start, no visibilitychange) lets its stream go too', () => {
    const streams = [];
    vi.stubGlobal('EventSource', class { constructor() { this.close = vi.fn(); streams.push(this); } });
    stopEvents();
    Object.defineProperty(document, 'hidden', { configurable: true, get: () => true });
    vi.useFakeTimers();
    startEvents();
    vi.advanceTimersByTime(BACKGROUND_STREAM_MS);
    expect(streams[0].close).toHaveBeenCalledTimes(1);
    hide(false);
    expect(streams).toHaveLength(2);
  });

  it('the Mac app keeps its stream in the background', () => {
    const streams = [];
    vi.stubGlobal('EventSource', class { constructor() { this.close = vi.fn(); streams.push(this); } });
    vi.stubGlobal('__TAURI__', { core: { invoke: () => Promise.resolve() } });
    stopEvents();
    startEvents();
    vi.useFakeTimers();
    hide(true);
    vi.advanceTimersByTime(BACKGROUND_STREAM_MS * 4);
    expect(streams).toHaveLength(1);
    expect(streams[0].close).not.toHaveBeenCalled();
  });

  it('with "Ton" on a background tab keeps its stream, so a new answer still chimes; switching it off frees the tab', () => {
    const streams = [];
    vi.stubGlobal('EventSource', class { constructor() { this.close = vi.fn(); streams.push(this); } });
    store.set({ appSettings: { language: 'de', sound: true } });
    stopEvents();
    startEvents();
    vi.useFakeTimers();
    hide(true);
    vi.advanceTimersByTime(BACKGROUND_STREAM_MS * 4);
    expect(streams[0].close).not.toHaveBeenCalled();
    store.set({ appSettings: { language: 'de', sound: false } }); // switched off on another device: the settings event
    vi.advanceTimersByTime(BACKGROUND_STREAM_MS);
    expect(streams[0].close).toHaveBeenCalledTimes(1);
    store.set({ appSettings: { language: 'de', sound: true } }); // on again (say in this tab's settings): the stream comes back
    expect(streams).toHaveLength(2);
    store.set({ appSettings: { language: 'de' } });
  });

  it('a tab that comes back quickly keeps its stream', () => {
    const streams = [];
    vi.stubGlobal('EventSource', class { constructor() { this.close = vi.fn(); streams.push(this); } });
    stopEvents();
    startEvents();
    vi.useFakeTimers();
    hide(true);
    vi.advanceTimersByTime(5_000);
    hide(false);
    vi.advanceTimersByTime(BACKGROUND_STREAM_MS);
    expect(streams).toHaveLength(1);
    expect(streams[0].close).not.toHaveBeenCalled();
  });
});

describe('error codes (CC-12)', () => {
  it('failure() keeps the server text, the status and the machine-readable code', () => {
    const error = failure({ status: 409 }, { error: 'Name is taken', code: 'name_taken' });
    expect([error.message, error.status, error.code]).toEqual(['Name is taken', 409, 'name_taken']);
    expect(failure({ status: 500 }, {}).code).toBe('');
    expect(failure({ status: 502 }).message).toBe('Fehler 502');
  });

  it('api() throws that error', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify({ error: 'Plugin lookup failed', code: 'upstream_unavailable' }), { status: 502, headers: { 'content-type': 'application/json' } })));
    const error = await api('plugins', 'GET', undefined, true).catch(value => value);
    expect([error.status, error.code]).toEqual([502, 'upstream_unavailable']);
  });
});

describe('"Immer erlauben" is not offered for risky reasons', () => {
  it('money, deletion, messages, publishing and account settings can never be allowed for good', () => {
    expect(NEVER_ALLOW).toEqual(['geld', 'loeschen', 'nachricht', 'veroeffentlichen', 'system']);
    for (const reason of NEVER_ALLOW) expect(canAlwaysAllow(reason), reason).toBe(false);
    expect(canAlwaysAllow('geheimnis')).toBe(true);
  });
  it('takes a missing or unknown approval mode as Auto, checks the current one and marks the default', () => {
    expect([undefined, null, 'x', 'auto'].map(id => approvalMode(id).id)).toEqual(['auto', 'auto', 'auto', 'auto']);
    const [{ items }] = approvalModeItems('all', undefined);
    expect(items.map(item => [item.id, item.selected, !!item.badge])).toEqual([['mode:ask', false, false], ['mode:auto', false, true], ['mode:all', true, false]]);
  });
});

describe('copyButton (CUI-10)', () => {
  it('shows a tick, then restores the button', () => {
    vi.useFakeTimers();
    const button = document.createElement('button');
    button.innerHTML = '<svg id="copy"></svg>';
    copyButton(button, true);
    expect(button.querySelector('#copy')).toBeNull();
    expect(button.querySelector('svg')).not.toBeNull();
    vi.advanceTimersByTime(2000);
    expect(button.querySelector('#copy')).not.toBeNull();
  });

  it('says so in words when a text button could not copy', () => {
    vi.useFakeTimers();
    const button = document.createElement('button');
    button.textContent = 'Adresse kopieren';
    copyButton(button, false);
    expect(button.textContent).toBe('Nicht kopiert');
    copyButton(button, true);
    expect(button.textContent.trim()).toBe('Kopiert');
    vi.advanceTimersByTime(2000);
    expect(button.textContent).toBe('Adresse kopieren');
  });
});

describe('program names', () => {
  it('has one name for every program, in the order the screens show them', () => {
    expect(HARNESS_ORDER).toEqual(['claude', 'codex', 'cursor', 'antigravity']);
    for (const id of HARNESS_ORDER) expect(HARNESS_LABELS[id]).toBeTruthy();
    expect(HARNESS_LABELS.pi).toBeUndefined();
    expect(HARNESS_LABELS.fake).toBe('Test');
  });
});

describe('toast (WJ-03)', () => {
  it('shows only errors, as one alert pill; success messages stay silent', async () => {
    const { toast } = await import('../../../crates/server/assets/core/app.js');
    toast('Gespeichert');
    expect(document.querySelector('#toast')).toBeNull();
    toast('Das hat nicht geklappt.', true);
    const pill = document.querySelector('#toast');
    expect(pill.getAttribute('role')).toBe('alert');
    expect(pill.textContent).toBe('Das hat nicht geklappt.');
    expect(pill.classList.contains('on')).toBe(true);
    toast('Zweiter Fehler', true);
    expect(document.querySelectorAll('#toast')).toHaveLength(1);
    expect(document.querySelector('#toast').textContent).toBe('Zweiter Fehler');
  });
  it('stands inside the element that fills the screen, and in the page again afterwards', async () => {
    const { toast } = await import('../../../crates/server/assets/core/app.js');
    const card = document.body.appendChild(document.createElement('div'));
    const pillsIn = home => [...document.querySelectorAll('#toast')].map(pill => pill.parentElement === home);
    Object.defineProperty(document, 'fullscreenElement', { configurable: true, get: () => card });
    try { toast('Im Vollbild', true); } finally { delete document.fullscreenElement; }
    expect(pillsIn(card)).toEqual([true]);
    toast('Danach', true);
    expect(pillsIn(document.body)).toEqual([true]);
    card.remove();
  });
});

describe('router', () => {
  it('reads the chat, the group and the pair page from the link', () => {
    expect(router.read('#bot=b%201')).toEqual({ kind: 'chat', type: 'bot', id: 'b 1' });
    expect(router.read('#group=g1')).toEqual({ kind: 'chat', type: 'group', id: 'g1' });
    expect(router.read('#pair=a1,b%2C2')).toEqual({ kind: 'pair', a: 'a1', b: 'b,2' });
    expect(router.read('')).toEqual({ kind: 'chat' });
  });

  it('a hand-edited link with a broken escape opens the chat instead of stopping the app', () => {
    expect(router.read('#pair=%E0,x')).toEqual({ kind: 'chat' });
    expect(router.read('#bot=%')).toEqual({ kind: 'chat' });
  });
});

describe('unread counts while nobody looks at the chat', () => {
  const hide = hidden => {
    Object.defineProperty(document, 'hidden', { configurable: true, get: () => hidden });
    document.dispatchEvent(new Event('visibilitychange'));
  };
  afterEach(() => { delete document.hidden; document.body.classList.remove('pair-open'); stopEvents(); });

  it('a hidden tab whose stream is closed asks every minute, so the title can count; showing it stops that', async () => {
    const calls = fakeServer([{ id: 'b1', name: 'Nova', unread: 1 }]), streams = [];
    vi.stubGlobal('EventSource', class { constructor() { this.close = vi.fn(); streams.push(this); } });
    store.set({ bots: [{ id: 'b1', name: 'Nova' }], groups: [], current: { id: 'b1' }, currentType: 'bot' });
    stopEvents();
    startEvents();
    vi.useFakeTimers();
    hide(true);
    await vi.advanceTimersByTimeAsync(BACKGROUND_STREAM_MS + 60_000);
    expect(calls).toContain('/api/state');
    await vi.waitFor(() => expect(store.get().bots[0].unread).toBe(1)); // the answer is read outside the fake timers
    expect(streams).toHaveLength(1);
    expect(calls.some(call => call.startsWith('POST'))).toBe(false);
    hide(false);
    const seen = calls.length;
    await vi.advanceTimersByTimeAsync(180_000);
    expect(calls.filter(call => call === '/api/state')).toHaveLength(calls.slice(0, seen).filter(call => call === '/api/state').length);
  });

  it('a chat behind the pair page is not read; it is once the page is gone', async () => {
    const calls = fakeServer();
    let stream;
    vi.stubGlobal('EventSource', class { constructor() { stream = this; this.close = vi.fn(); } });
    store.set({ bots: [{ id: 'b1' }], current: { id: 'b1' }, currentType: 'bot' });
    stopEvents();
    startEvents();
    document.body.classList.add('pair-open');
    stream.onmessage({ data: JSON.stringify({ type: 'message', bot: { id: 'b1', unread: 1 }, message: { id: 1 } }) });
    expect(calls).not.toContain('POST /api/bots/b1/read');
    expect(store.get().bots[0].unread).toBe(1);
    document.body.classList.remove('pair-open');
    readCurrent();
    expect(calls).toContain('POST /api/bots/b1/read');
    expect(store.get().bots[0].unread).toBe(0);
  });
});
