import { lang, languageReloading, saveLanguage, t, useLanguage } from './i18n.js';
import { germanError, layoutGlide } from './ui.js';
import { svg } from './icons.js';
import { archiveOf } from './archive.js';

export function createStore(initial = {}) {
  let state = { ...initial };
  const listeners = new Set();
  return {
    get: () => state,
    set(patch) {
      const previous = state;
      state = { ...state, ...patch };
      listeners.forEach(listener => listener(state, previous));
      return state;
    },
    subscribe(listener) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  };
}

export const store = createStore({
  bots: [],
  groups: [],
  serverState: {},
  current: null,
  currentType: 'bot',
  connected: false,
});

/** OrbitBot runs straight on the user's Mac: no server and no computer of the Orbis' own (`computer` in GET /api/state). */
export const onThisMac = () => store.get().serverState?.computer === 'mac';
/** Whether this server can do `what` (`can` in GET /api/state). Only a server straight on the Mac leaves something out of
 *  the screens; every other one, and one too old to say, keeps all of it. */
export const can = what => !onThisMac() || store.get().serverState.can?.[what] !== false;
/** The user pays every purchase in their own browser, and OrbitBot never asks for a card. */
export const paysSelf = () => onThisMac() && store.get().serverState.can?.pay === 'self';

/** The browser of the Orbis on this Mac: `ready`, `chrome` (the user installs Google Chrome) or `loading` (the server brings the rest). */
export const macBrowser = () => can('browser') ? 'ready' : store.get().serverState.browserMissing === 'loading' ? 'loading' : 'chrome';
export const CHROME_URL = 'https://www.google.com/chrome/';

// Only error pills exist. The "Kopiert" / "Gespeichert" pills were removed on purpose, so toast(text) without the error flag
// shows nothing. An error is one calm pill (#toast, CSS `.toast` in orbitbot.css) that a screen announces with role="alert";
// a second error replaces the text of the first. A place that shows its own inline error must not also call this.
export const toast = (text, error = false) => {
  if (!error || !text) return;
  let pill = document.querySelector('#toast');
  if (!pill) {
    pill = document.createElement('div');
    pill.id = 'toast';
    pill.className = 'toast error';
    pill.setAttribute('role', 'alert');
  }
  // In full screen the browser draws only what is inside the element that fills it (the file preview's window), as in core/popover.js.
  const full = document.fullscreenElement || document.webkitFullscreenElement, home = full && !full.matches('video') ? full : document.body;
  if (pill.parentElement !== home) home.append(pill);
  pill.innerHTML = svg('alert', 16);
  pill.append(Object.assign(document.createElement('span'), { textContent: text }));
  void pill.offsetWidth; // a new error while one is shown starts the entry again
  pill.classList.add('on');
  clearTimeout(pill._out);
  pill._out = setTimeout(() => pill.classList.remove('on'), 4500);
};

/** A failed save says why in its dialog; if that was closed meanwhile (Escape), in a toast. */
export const showFailure = (line, text) => { if (line?.isConnected) line.textContent = text; else toast(text, true); };

/** Inline copy feedback (the bottom pills are gone): the button shows a tick, or "Nicht kopiert", for a moment. */
export function copyButton(button, ok) {
  if (!button) return;
  clearTimeout(button._copied);
  button._before ??= { html: button.innerHTML, title: button.title };
  const text = button.textContent.trim();
  button.innerHTML = ok ? (text ? `${svg('check', 14)} ${t('Kopiert', 'Copied')}` : svg('check', 14)) : (text ? t('Nicht kopiert', 'Not copied') : svg('x', 14));
  if (button.title) button.title = ok ? t('Kopiert', 'Copied') : t('Nicht kopiert', 'Not copied');
  button._copied = setTimeout(() => { button.innerHTML = button._before.html; button.title = button._before.title; button._before = undefined; }, 1600);
}

/** The Error for a failed response: raw server text as `message`, plus `status` and the machine-readable `code`. */
export function failure(response, value = {}) {
  const error = new Error(value?.error || t(`Fehler ${response.status}`, `Error ${response.status}`));
  error.status = response.status;
  error.code = value?.code || '';
  return error;
}

// Bound the whole request, including the body. Writes can wait on a program or an external service.
export async function api(path, method = 'GET', body, quiet = false, timeout = method === 'GET' ? 60_000 : 150_000) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeout);
  try {
    const response = await fetch(`/api/${path}`, {
      method, cache: 'no-store', signal: controller.signal,
      headers: body !== undefined ? { 'content-type': 'application/json' } : {},
      body: body !== undefined ? JSON.stringify(body) : undefined,
    });
    if (response.status === 204 || response.status === 205) return {};
    let value;
    try { value = await response.json(); }
    catch {
      if (!response.ok) throw failure(response);
      throw failure(response, { code: 'invalid_json', error: t('Die Antwort war unvollständig. Versuch es noch einmal.', 'The answer was incomplete. Try again.') });
    }
    if (!response.ok) throw failure(response, value);
    return value;
  } catch (cause) {
    const error = controller.signal.aborted ? Object.assign(new Error('Request timed out'), { code: 'timeout' }) : cause;
    if (!quiet) toast(germanError(error), true);
    throw error;
  } finally {
    clearTimeout(timer);
  }
}

// ---------------------------------------------------------------- one shared live event stream

const serverListeners = new Set();
/** Subscribes to every server event (already parsed); returns an unsubscribe function. */
export function onServerEvent(listener) { serverListeners.add(listener); return () => serverListeners.delete(listener); }

const keyOf = (type, id) => `${type}:${id}`;
export const botById = id => store.get().bots.find(bot => bot.id === id);
export const groupById = id => store.get().groups.find(group => group.id === id);
/** The open direct chat's Orbi, or undefined (a group or no chat is open). */
export const currentBot = () => store.get().currentType === 'bot' ? botById(store.get().current?.id) : undefined;
/** The open group chat's group, or undefined (a direct chat or no chat is open). */
export const currentGroup = () => store.get().currentType === 'group' ? groupById(store.get().current?.id) : undefined;

function putItem(list, item) {
  const next = [...store.get()[list]];
  const index = next.findIndex(entry => entry.id === item.id);
  if (index < 0) next.push(item); else next[index] = { ...next[index], ...item };
  const patch = { [list]: next };
  const type = list === 'bots' ? 'bot' : 'group', state = store.get();
  if (state.currentType === type && state.current?.id === item.id) patch.current = next[index < 0 ? next.length - 1 : index];
  store.set(patch);
}
export const putBot = bot => putItem('bots', bot);
/** An Orbi from a save's answer: its settings count, but its run state (working, paused …) may already be older than the live
 *  events that arrived meanwhile, so the known run state stays. */
const RUN_STATE = ['working', 'waiting', 'paused', 'takeover', 'status', 'groupId'];
export const putSavedBot = bot => putBot(botById(bot.id) ? Object.fromEntries(Object.entries(bot).filter(([key]) => !RUN_STATE.includes(key))) : bot);
export const putGroup = group => putItem('groups', group);

function fallbackChat(state = store.get()) {
  const main = state.bots.find(bot => bot.primary) || state.bots[0];
  if (main) return { type: 'bot', id: main.id };
  return state.groups[0] ? { type: 'group', id: state.groups[0].id } : null;
}

function removeItem(list, id) {
  const type = list === 'bots' ? 'bot' : 'group';
  store.set({ [list]: store.get()[list].filter(item => item.id !== id) });
  const state = store.get();
  if (state.currentType === type && state.current?.id === id) {
    const next = fallbackChat(state);
    if (next) selectChat(next.type, next.id); else store.set({ current: null, currentType: 'bot' });
  }
}

const isCurrent = (type, id) => store.get().currentType === type && store.get().current?.id === id;
function markRead(chat, type = 'bot') {
  if (!chat?.unread || !isCurrent(type, chat.id) || !chatInView()) return false;
  api(`${type === 'group' ? 'groups' : 'bots'}/${chat.id}/read`, 'POST', {}, true).catch(() => {});
  return true;
}

/** The open chat is on screen: the window is visible and neither the pair page nor the settings cover it. */
export const chatInView = () => !document.hidden && !document.body.classList.contains('pair-open') && !location.hash.startsWith('#pair=') && !document.querySelector('.st-window.open');

/** Reads what arrived in the open chat while nobody saw it; called whenever it comes back into view. */
export function readCurrent() {
  const { current, currentType } = store.get();
  if (markRead(current, currentType)) putItem(currentType === 'group' ? 'groups' : 'bots', { id: current.id, unread: 0 });
}
document.addEventListener('visibilitychange', readCurrent);

/** Puts a chat from the server into the store; the open chat the user is looking at counts as read (POST …/read). */
const putSeen = (chat, type = 'bot') => putItem(type === 'group' ? 'groups' : 'bots', markRead(chat, type) ? { ...chat, unread: 0 } : chat);

/** Applies the event to the shared store before the screens see it. */
function reduce(value) {
  if ((value.type === 'bot' || value.type === 'message') && value.bot) putSeen(value.bot);
  else if (value.type === 'status' && value.botId && botById(value.botId)) putBot({ id: value.botId, working: value.working, status: value.status });
  else if (value.type === 'botDeleted') removeItem('bots', value.botId);
  else if (value.type === 'group' && value.group) putSeen(value.group, 'group');
  else if (value.type === 'groupDeleted') removeItem('groups', value.groupId);
  // A cleared chat has nothing unread. The server sends no new group with it, so the badge is reset here.
  else if (value.type === 'messagesCleared' && value.chatType === 'group' && groupById(value.chatId)) putGroup({ id: value.chatId, unread: 0 });
  else if (value.type === 'messagesCleared' && value.chatType === 'bot' && botById(value.chatId)?.unread) putBot({ id: value.chatId, unread: 0 });
  else if (value.type === 'settings' && value.settings) applyAppSettings(value.settings);
}

let source = null, resyncing = null, lastEventId = '';
/** A stream the browser closed for good is opened again after REOPEN_MIN_MS, doubling up to REOPEN_MAX_MS. */
export const REOPEN_MIN_MS = 1_000, REOPEN_MAX_MS = 30_000;
let reopenTimer = 0, reopenDelay = REOPEN_MIN_MS;
/**
 * The server sends a `ping` event at least every 15 s (main.rs EVENT_PING). A stream that brings nothing for longer was
 * left half-open (a tunnel or proxy that kept the page's end after a server restart): the browser still calls it open,
 * but no event comes through it any more. The page then closes it and opens a new one, whose first open resyncs.
 */
export const STREAM_SILENCE_MS = 45_000;
let silenceTimer = 0;
/** A resync whose reads failed runs again after this long, doubling up to REOPEN_MAX_MS: the gap must not stay under "Live". The
 *  first failure was said, the tries after it are quiet. */
export const RESYNC_RETRY_MS = 3_000;
let resyncTimer = 0, resyncDelay = RESYNC_RETRY_MS;
/**
 * Reloads Orbis and groups, then tells the screens (`orbit:resync`) to drop their caches. Used after
 * the stream reconnected or the server says events were missed; unlike a page reload it keeps drafts.
 */
export function resync({ quiet = false } = {}) {
  const before = store.get().appSettings;
  let failed = false;
  clearTimeout(resyncTimer);
  resyncing ||= Promise.all([
    reloadState({ quiet }).catch(() => { failed = true; }),
    api('settings', 'GET', undefined, true).then(value => {
      if (store.get().appSettings === before) applyAppSettings(value);
    }).catch(() => { failed = true; }),
  ]).then(() => { window.dispatchEvent(new CustomEvent('orbit:resync')); }).finally(() => {
    resyncing = null;
    if (!failed) { resyncDelay = RESYNC_RETRY_MS; return; }
    // Without a stream there is nothing to do: the first open of the next one resyncs.
    resyncTimer = setTimeout(() => { if (source) resync({ quiet: true }); }, resyncDelay);
    resyncDelay = Math.min(resyncDelay * 2, REOPEN_MAX_MS);
  });
  return resyncing;
}

/** Opens the single EventSource of the page (idempotent). */
export function startEvents() {
  if (source) return source;
  clearInterval(hiddenPoll);
  // A new stream asks for what the old one missed: the browser sends `Last-Event-ID` only on its own reconnects, not after a
  // stream this page closed (a silent one after sleep, one the browser gave up).
  source = new EventSource(lastEventId ? `/api/events?after=${encodeURIComponent(lastEventId)}` : '/api/events');
  // The first open follows the snapshot boot() loaded, so events in between may be missing: one soft resync.
  // After a drop the browser reconnects with `Last-Event-ID`; the server replays what was missed, or sends
  // a `resync` event when it cannot (see onmessage), so a reconnect needs no reload of its own.
  // Without any event id seen, a reconnect sends no `Last-Event-ID` and the server cannot replay: resync then too.
  let first = true, seen = false, heard = Date.now();
  const stream = source;
  const alive = () => { heard = Date.now(); };
  const watch = delay => {
    clearTimeout(silenceTimer);
    silenceTimer = setTimeout(() => {
      if (source !== stream) return;
      const quiet = Date.now() - heard;
      if (quiet < STREAM_SILENCE_MS) { watch(STREAM_SILENCE_MS - quiet); return; }
      stopEvents();
      store.set({ connected: false });
      startEvents();
    }, delay);
  };
  watch(STREAM_SILENCE_MS);
  source.addEventListener?.('ping', alive);
  source.onopen = () => { alive(); store.set({ connected: true }); reopenDelay = REOPEN_MIN_MS; if (first || !seen) resync(); first = false; };
  source.onerror = () => {
    store.set({ connected: false });
    // The browser retries a dropped stream by itself, but gives up for good (readyState CLOSED) when an attempt gets
    // no stream back, e.g. while the server restarts after an update. Then the page opens a new one, waiting a little
    // longer each time; its first open resyncs (no Last-Event-ID), so nothing sent in the meantime is lost.
    if (stream.readyState !== 2) return;
    clearTimeout(reopenTimer);
    reopenTimer = setTimeout(() => { if (source === stream) { stopEvents(); startEvents(); } }, reopenDelay);
    reopenDelay = Math.min(reopenDelay * 2, REOPEN_MAX_MS);
  };
  source.onmessage = event => {
    alive();
    if (event.lastEventId) { seen = true; lastEventId = event.lastEventId; }
    let value;
    try { value = JSON.parse(event.data); } catch { return; }
    if (value.type === 'resync') { resync(); return; }
    reduce(value);
    serverListeners.forEach(listener => { try { listener(value); } catch (error) { console.error(error); } });
  };
  armBackground(); // a tab opened in the background (Cmd-click) is hidden from the start and gets no visibilitychange
  return source;
}

/** Closes the live stream of the page; the next startEvents() opens a new one (and resyncs on its first open). */
export function stopEvents() {
  clearTimeout(resyncTimer);
  clearTimeout(reopenTimer);
  clearTimeout(silenceTimer);
  clearInterval(hiddenPoll);
  source?.close?.();
  source = null;
}

// A browser opens at most six connections to one server at a time (HTTP/1.1), and the live stream of every tab holds
// one for good: with six OrbitBot tabs open, every request of the next tab waits until it times out ("Das hat zu lange
// gedauert"). A tab that stays in the background for a while lets its stream go and opens it again once it is shown;
// the resync on that first open (see onopen) brings what it missed. The Mac app has its own window and keeps it. With
// "Ton" on, the tab keeps it too: the chime for a new Orbi answer (settings.js chimeFor) is meant for a tab nobody looks at.
export const BACKGROUND_STREAM_MS = 30_000;
/** Without its stream the hidden tab still asks for Orbis and groups this often, so its title can count new answers. */
const HIDDEN_POLL_MS = 60_000;
let backgroundTimer = 0, streamPaused = false, hiddenPoll = 0;
const keepsStream = () => hasNative() || store.get().appSettings?.sound === true;
function armBackground() {
  clearTimeout(backgroundTimer);
  if (!document.hidden || keepsStream()) {
    if (streamPaused) { streamPaused = false; startEvents(); }
  } else if (source) {
    backgroundTimer = setTimeout(() => { if (document.hidden && source && !keepsStream()) {
      stopEvents(); streamPaused = true;
      hiddenPoll = setInterval(() => reloadState({ quiet: true }).catch(() => {}), HIDDEN_POLL_MS); // short requests: no connection is held
    } }, BACKGROUND_STREAM_MS);
  }
}
document.addEventListener('visibilitychange', armBackground);
store.subscribe((state, previous) => { if (state.appSettings?.sound !== previous.appSettings?.sound) armBackground(); });

// ---------------------------------------------------------------- current chat

// A snapshot can arrive after a live update, creation or deletion. Keep only the newer changes.
function mergeSnapshot(snapshot, before, now) {
  if (before === now) return snapshot;
  const previous = new Map(before.map(item => [item.id, item]));
  const merged = new Map(snapshot.map(item => [item.id, item]));
  for (const item of now) {
    if (previous.get(item.id) !== item) merged.set(item.id, item);
    previous.delete(item.id);
  }
  for (const id of previous.keys()) merged.delete(id);
  return [...merged.values()];
}

/** Reloads Orbis and groups, e.g. when a chat was created before its live event arrived. */
let reloadSequence = 0;
export async function reloadState({ quiet = false } = {}) {
  const sequence = ++reloadSequence, before = store.get();
  const [serverState, groupSnapshot] = await Promise.all(['state', 'groups'].map(path => api(path, 'GET', undefined, quiet)));
  if (sequence !== reloadSequence) return;
  const now = store.get(), { current, currentType } = now;
  let bots = mergeSnapshot(serverState.bots, before.bots, now.bots);
  let groups = mergeSnapshot(groupSnapshot, before.groups, now.groups);
  let fresh = current && (currentType === 'group' ? groups : bots).find(item => item.id === current.id);
  // The open chat is on screen: what the snapshot counts as unread there (messages while the stream was closed) is read.
  // It goes into the store read in the same update, so the title, the sidebar and the badge never show the old count.
  if (fresh && markRead(fresh, currentType)) {
    const read = { ...fresh, unread: 0 }, swap = list => list.map(item => item === fresh ? read : item);
    if (currentType === 'group') groups = swap(groups); else bots = swap(bots);
    fresh = read;
  }
  const patch = { serverState: { ...serverState, bots }, bots, groups };
  if (fresh) patch.current = fresh;
  store.set(patch);
  markLoaded();
  if (current && !fresh) { const next = fallbackChat(); if (next) await selectChat(next.type, next.id); else store.set({ current: null, currentType: 'bot' }); } // the open chat was deleted meanwhile
}

/** Opens a direct or group chat; resolves once it is the current chat. */
export async function selectChat(type, id) {
  const held = document.body.classList.contains('nav-open') && document.activeElement?.closest('.side');
  document.body.classList.remove('nav-open');
  let chat = type === 'group' ? groupById(id) : botById(id);
  if (!chat) { await reloadState().catch(() => {}); chat = type === 'group' ? groupById(id) : botById(id); }
  if (!chat) return false;
  // On a phone the right panel lies over the chat: who picks a chat wants to see it, not the details of the last one.
  if (nav.get().panel && matchMedia('(max-width: 760px)').matches) nav.setPanel(null);
  if (!(store.get().currentType === type && store.get().current?.id === id)) {
    store.set({ current: chat, currentType: type });
  }
  router.write(type, id);
  if (held) document.querySelector('#pill')?.focus({ preventScroll: true }); // the row goes with the navigation: the keyboard goes on in the chat (now shown, also after the pair page)
  return true;
}

export { keyOf as chatKey };

export const router = {
  read(hash = location.hash) {
    try {
      const pair = hash.match(/^#pair=([^,]+),(.+)$/); // the pair page (pair.js): every message between two Orbis, shown in place of the chat
      if (pair) return { kind: 'pair', a: decodeURIComponent(pair[1]), b: decodeURIComponent(pair[2]) };
      const match = hash.match(/^#(bot|group)=(.+)$/);
      return match ? { kind: 'chat', type: match[1], id: decodeURIComponent(match[2]) } : { kind: 'chat' };
    } catch {
      return { kind: 'chat' }; // a hand-edited link such as #pair=%E0,x opens the chat; it never stops the app from starting
    }
  },
  write(type, id) {
    history.replaceState(null, '', `#${type}=${encodeURIComponent(id)}`);
    window.dispatchEvent(new CustomEvent('orbit:route')); // replaceState raises no hashchange: the pair page closes on this
  },
};

export const RAIL = {
  links: { std: 335, min: 280, max: 440 }, /* the server takes 260 (older builds saved it); clamped here */
  right: { std: 300, min: 300, max: 520 },  /* = the server's panelWidth limit 300..520 (settings.rs) */
  small: 104,  /* = --raster-schiene */
};

const NAV_KEY = 'orbit.leisten.v1';
const clamp = (value, limits) => typeof value === 'number' && Number.isFinite(value)
  ? Math.round(Math.min(limits.max, Math.max(limits.min, value)))
  : limits.std;

// Older servers return the original default pair even before either divider was moved.
// Preserve individually resized columns. Never write a migration on page load.
function railWidths(left, right) {
  if (left === 336 && right === 340) return { sidebarWidth: RAIL.links.std, panelWidth: RAIL.right.std };
  return { sidebarWidth: clamp(left, RAIL.links), panelWidth: clamp(right, RAIL.right) };
}

function loadNav() {
  try {
    const saved = JSON.parse(localStorage.getItem(NAV_KEY) || '{}');
    return {
      ...railWidths(saved.links, saved.rechts), // stored field names are a storage contract (German)
      sidebarCollapsed: saved.klein === true,
    };
  } catch {
    return { sidebarWidth: RAIL.links.std, panelWidth: RAIL.right.std, sidebarCollapsed: false };
  }
}

const CHAT_MIN = 480; // the chat column keeps at least this much between the two bars

export function maxWidth(side, other) {
  const limits = RAIL[side];
  const free = window.innerWidth - other - CHAT_MIN;
  return Math.max(limits.min, Math.min(limits.max, free));
}

export function cssWidth(side, width, other) {
  const limits = RAIL[side];
  return `clamp(${limits.min}px, min(${width}px, 100vw - ${other}px - ${CHAT_MIN}px), ${Math.max(width, limits.min)}px)`;
}

function createNav() {
  let state = { main: { kind: 'chat' }, panel: null, ...loadNav() };
  const listeners = new Set();
  const notify = previous => {
    try {
      localStorage.setItem(NAV_KEY, JSON.stringify({ links: state.sidebarWidth, rechts: state.panelWidth, klein: state.sidebarCollapsed }));
    } catch {}
    // A sidebar or panel that opens or closes glides (compositor-only, ui.js); a drag or a window resize just follows.
    const moves = state.sidebarCollapsed !== previous.sidebarCollapsed || !!state.panel !== !!previous.panel;
    if (moves && !document.body.classList.contains('rail-dragging')) layoutGlide(applyNav); else applyNav();
    listeners.forEach(listener => listener(state, previous));
  };
  const set = patch => {
    const previous = state;
    state = { ...state, ...patch };
    notify(previous);
  };
  return {
    get: () => state,
    subscribe(listener) { listeners.add(listener); return () => listeners.delete(listener); },
    go: main => set({ main }),
    setPanel: panel => set({ panel: panel || null }),
    toggleSidebar: () => set({ sidebarCollapsed: !state.sidebarCollapsed }),
    setSidebarWidth: sidebarWidth => set({ sidebarWidth: clamp(sidebarWidth, RAIL.links) }),
    setPanelWidth: panelWidth => set({ panelWidth: clamp(panelWidth, RAIL.right) }),
  };
}

export const nav = createNav();

export function applyNav() {
  if (typeof document === 'undefined') return;
  const state = nav.get();
  const right = state.panel ? state.panelWidth : 0;
  const left = state.sidebarCollapsed ? RAIL.small : state.sidebarWidth;
  document.documentElement.style.setProperty('--sw', state.sidebarCollapsed ? `${RAIL.small}px` : cssWidth('links', state.sidebarWidth, right));
  document.documentElement.style.setProperty('--rw', cssWidth('right', state.panelWidth, left));
  document.documentElement.style.setProperty('--sbw', cssWidth('links', state.sidebarWidth, 0));
  document.body.classList.toggle('mini', state.sidebarCollapsed);
  document.body.classList.toggle('panel', !!state.panel);
  // Too narrow for sidebar + panel + a readable chat (D15): the panel floats over the chat, like in the phone layout.
  document.body.classList.toggle('panel-over', !!state.panel && window.innerWidth < left + state.panelWidth + CHAT_MIN);
  document.querySelectorAll('[data-resize="sidebar"]').forEach(el => el.setAttribute('aria-valuenow', state.sidebarWidth));
  document.querySelectorAll('[data-resize="panel"]').forEach(el => el.setAttribute('aria-valuenow', state.panelWidth));
}

// ---------------------------------------------------------------- appearance and app settings

// The server (GET/PUT /api/settings) owns every setting; this browser caches theme, motion and
// accent only so the first paint does not flash.
const SETTINGS_KEY = 'orbit.ui-settings.v1';
const DEFAULT_ACCENT = '#f5f5f5';
let uiSettings = { theme: 'dark', reduceMotion: null, accent: DEFAULT_ACCENT };
try { uiSettings = { ...uiSettings, ...JSON.parse(localStorage.getItem(SETTINGS_KEY) || '{}') }; } catch {}
const systemTheme = matchMedia('(prefers-color-scheme: light)');

export function settings() { return { ...uiSettings }; }


export function applySettings(patch = {}) {
  uiSettings = { ...uiSettings, ...patch };
  try { localStorage.setItem(SETTINGS_KEY, JSON.stringify(uiSettings)); } catch {}
  // The Mac app paints its own windows (setup, permission helper) in the chosen theme too.
  if (hasNative()) nativeInvoke('set_app_theme', { theme: uiSettings.theme }).catch(() => {});
  // And its menu bar and dialogs speak the language of this page.
  if (hasNative()) nativeInvoke('set_app_language', { language: document.documentElement.lang }).catch(() => {});
  const theme = uiSettings.theme === 'system' ? (systemTheme.matches ? 'light' : 'dark') : uiSettings.theme;
  document.documentElement.dataset.themeChoice = uiSettings.theme;
  document.documentElement.dataset.theme = theme;
  if (uiSettings.reduceMotion === true) document.documentElement.dataset.motion = 'reduce';
  else if (uiSettings.reduceMotion === false) document.documentElement.dataset.motion = 'allow';
  else delete document.documentElement.dataset.motion;
  document.querySelector('meta[name="theme-color"]')?.setAttribute('content', theme === 'light' ? '#fafafa' : '#121212');
  window.dispatchEvent(new CustomEvent('orbit:theme', { detail: { theme } }));
}

/** The look picked in the first-run setup, shown until it is saved or dropped (null): settings that arrive meanwhile keep it. */
let themePreview = null;
export function previewTheme(theme) {
  themePreview = theme || null;
  applySettings({ theme: themePreview || store.get().appSettings?.theme || 'dark' });
}

systemTheme.addEventListener('change', () => {
  if (uiSettings.theme === 'system') applySettings();
});

const motionValue = value => value === 'on' ? true : value === 'off' ? false : null;
let applyingServer = false, settingsLoaded = false, languageFilled = false;

/** Applies server settings: theme, motion, accent, pins, archived chats and the sidebar/panel widths. */
export function applyAppSettings(value) {
  if (!value) return;
  settingsLoaded = true;
  useLanguage(value.language); // a changed language reloads the page in it
  // A new server has no language yet: it takes this page's (the browser's), once, so the server's own texts and the
  // first greeting match the UI. The answer brings the same language back, so nothing reloads.
  if (value.language == null && !languageFilled && !languageReloading()) {
    languageFilled = true;
    api('settings', 'PUT', { language: lang }, true).then(applyAppSettings).catch(() => { languageFilled = false; });
  }
  serverSide = { categories: Array.isArray(value.orbiCategories) ? value.orbiCategories : [], pins: Array.isArray(value.pins) ? value.pins : null };
  store.set({ appSettings: value, archived: archiveOf(value), ...shownSide() });
  applySettings({ theme: themePreview || value.theme || 'dark', reduceMotion: motionValue(value.reduceMotion), accent: DEFAULT_ACCENT });
  const sidebar = value.sidebar;
  if (!sidebar) return;
  applyingServer = true;
  const state = nav.get();
  const { sidebarWidth, panelWidth } = railWidths(sidebar.width, sidebar.panelWidth);
  if (typeof sidebar.width === 'number' && sidebarWidth !== state.sidebarWidth) nav.setSidebarWidth(sidebarWidth);
  if (typeof sidebar.panelWidth === 'number' && panelWidth !== state.panelWidth) nav.setPanelWidth(panelWidth);
  if (typeof sidebar.collapsed === 'boolean' && sidebar.collapsed !== nav.get().sidebarCollapsed) nav.toggleSidebar();
  applyingServer = false;
}

/** Saves a settings patch and applies the answer. */
export async function saveSettings(patch, quiet = false) {
  const send = body => api('settings', 'PUT', body, quiet);
  const saved = patch.language
    ? await saveLanguage(patch.language, language => send({ ...patch, language }))
    : await send(patch);
  applyAppSettings(saved);
  return saved;
}

/* The sidebar categories, and the pins that move with them. A change is a function over `{categories, pins}` that may run
   more than once (it names ids and values, never "flip" or "one up"). Shown is the server's state with the changes still on
   their way on top; they are sent one after another, each with the list it was made on (`orbiCategoriesBase`), so no
   other window or device is overwritten: the server answers 409 and the change is made again on the new list. */
let serverSide = { categories: [], pins: null };
const pending = []; // { change, quiet, done }
const shownSide = () => pending.reduce((state, { change }) => change(state), serverSide);

async function sendSidebar(change) {
  for (let tries = 1; ; tries += 1) {
    const next = change(serverSide);
    if (JSON.stringify(next) === JSON.stringify(serverSide)) return;
    const body = { orbiCategories: next.categories, orbiCategoriesBase: serverSide.categories };
    if (next.pins !== serverSide.pins) body.pins = next.pins;
    try { applyAppSettings(await api('settings', 'PUT', body, true)); return; }
    catch (error) {
      if (error.code !== 'categories_changed' || tries === 3) throw error;
      applyAppSettings(await api('settings', 'GET', undefined, true));
    }
  }
}

/** Shows the change at once and saves it after the ones before it; a refused one is taken back and said (`quiet`: the caller
 *  says it). Resolves to the error of this change, or null once it is saved. */
export function changeSidebar(change, quiet = false) {
  const saved = new Promise(done => { pending.push({ change, quiet, done }); });
  store.set(shownSide());
  if (pending.length === 1) sendPending(); // else the running send goes on with it
  return saved;
}
async function sendPending() {
  while (pending.length) {
    const { change, quiet, done } = pending[0];
    let failed = null;
    try { await sendSidebar(change); }
    catch (error) { failed = error; if (!quiet) toast(germanError(error), true); }
    pending.shift();
    store.set(shownSide());
    done(failed);
  }
}

let navTimer = 0;
nav.subscribe((state, previous) => {
  if (applyingServer || !settingsLoaded) return;
  if (state.sidebarWidth === previous.sidebarWidth && state.panelWidth === previous.panelWidth && state.sidebarCollapsed === previous.sidebarCollapsed) return;
  clearTimeout(navTimer);
  navTimer = setTimeout(() => saveSettings({ sidebar: { collapsed: state.sidebarCollapsed, width: state.sidebarWidth, panelWidth: state.panelWidth } }, true).catch(() => {}), 400);
});

// Dragging a sidebar edge: the column follows the pointer 1:1 (body.rail-dragging turns the column
// transition off). Pushed far enough in, the left sidebar snaps to the rail and the right panel
// closes; pulled back out, the rail opens again. The settings navigation uses the same width.
const COLLAPSE = 90; // px past the minimum width before the sidebar collapses or the panel closes

function bindResize(handle, side) {
  let start = null;
  const isLeft = side === 'links';
  const limits = RAIL[side];
  const setter = value => isLeft ? nav.setSidebarWidth(value) : nav.setPanelWidth(value);
  const current = () => isLeft ? nav.get().sidebarWidth : nav.get().panelWidth;
  const finish = event => {
    if (!start) return;
    start = null;
    handle.classList.remove('dragging');
    document.body.classList.remove('rail-dragging');
    document.body.style.cursor = '';
    document.body.style.userSelect = '';
    if (event?.pointerId !== undefined && handle.hasPointerCapture(event.pointerId)) handle.releasePointerCapture(event.pointerId);
  };
  handle.addEventListener('pointerdown', event => {
    if (event.button !== 0) return;
    event.preventDefault();
    handle.setPointerCapture(event.pointerId);
    // The edge's own x at the start, so the edge stays exactly under the pointer.
    const collapsed = isLeft && !handle.dataset.settings && nav.get().sidebarCollapsed;
    start = { x: event.clientX, width: collapsed ? RAIL.small : current() };
    handle.classList.add('dragging');
    document.body.classList.add('rail-dragging');
    document.body.style.cursor = 'col-resize';
    document.body.style.userSelect = 'none';
  });
  handle.addEventListener('pointermove', event => {
    if (!start) return;
    const raw = start.width + (event.clientX - start.x) * (isLeft ? 1 : -1);
    const state = nav.get();
    if (isLeft && !handle.dataset.settings) {
      const collapse = raw < limits.min - COLLAPSE;
      if (collapse !== state.sidebarCollapsed) nav.toggleSidebar();
      if (collapse) return;
    } else if (!isLeft && raw < limits.min - COLLAPSE) {
      nav.setPanel(null);
      finish(event);
      return;
    }
    const other = isLeft ? (state.panel ? state.panelWidth : 0) : (state.sidebarCollapsed ? RAIL.small : state.sidebarWidth);
    setter(clamp(raw, { ...limits, max: maxWidth(side, other) }));
  });
  handle.addEventListener('pointerup', finish);
  handle.addEventListener('pointercancel', finish);
  handle.addEventListener('lostpointercapture', finish);
  handle.addEventListener('dblclick', () => setter(limits.std));
  handle.addEventListener('keydown', event => {
    const delta = event.key === 'ArrowLeft' ? -16 : event.key === 'ArrowRight' ? 16 : 0;
    if (!delta) return;
    event.preventDefault();
    setter(clamp(current() + delta * (isLeft ? 1 : -1), limits));
  });
}

export { bindResize };

/** In the Mac app (Tauri) the page can call native commands; in a browser there is no such thing. */
export const hasNative = () => typeof window.__TAURI__?.core?.invoke === 'function';
export const nativeInvoke = (command, args = {}) => window.__TAURI__.core.invoke(command, args);

// Mac app: like a native title bar, the whole top strip moves the window (double click zooms), except
// on controls. Areas marked data-tauri-drag-region keep Tauri's own handler.
const DRAG_HANDLE = 56;
const OPERABLE = 'button, a, input, textarea, select, label, [role="button"], [role="separator"], [contenteditable], [data-tauri-drag-region], .pop, .modal, .resize-handle';
function bindWindowDrag() {
  if (!hasNative()) return;
  document.addEventListener('mousedown', event => {
    if (event.button !== 0 || event.clientY > DRAG_HANDLE || event.target.closest(OPERABLE)) return;
    event.preventDefault();
    nativeInvoke(event.detail === 2 ? 'plugin:window|internal_toggle_maximize' : 'plugin:window|start_dragging').catch(() => {});
  });
}

export function initFoundation() {
  bindWindowDrag();
  applySettings();
  applyNav();
  document.querySelectorAll('[data-resize="sidebar"]').forEach(handle => bindResize(handle, 'links'));
  document.querySelectorAll('[data-resize="panel"]').forEach(handle => bindResize(handle, 'right'));
  window.addEventListener('resize', applyNav);
}

// ---------------------------------------------------------------- boot

function showConnection() {
  const el = document.querySelector('#connection');
  if (!el) return;
  const offline = !store.get().connected;
  el.classList.toggle('offline', offline);
  el.querySelector('span').textContent = offline ? t('Verbinde …', 'Connecting …') : 'Live';
}

function chatFromHash() {
  const route = router.read();
  if (route.kind === 'pair') return botById(route.a) ? { type: 'bot', id: route.a } : null; // behind the pair page lies the chat it was opened from
  if (!route.type) return null;
  const exists = route.type === 'group' ? groupById(route.id) : botById(route.id);
  return exists ? { type: route.type, id: route.id } : null;
}

let markLoaded, loadedNow = false;
/** Resolves once the first server state (Orbis, groups) is in the store. Until then `store.get().bots` is the empty start
 *  value, not "no Orbis": a screen that lists something per Orbi (settings restored right after a reload) waits for it. */
export const stateLoaded = new Promise(resolve => { markLoaded = resolve; });
/** The same, for a render that cannot wait: false while the server state is still on its way (a slow or unreachable
 *  server), so the chat and the sidebar show "loading" instead of the first-start page "Lege deinen ersten Orbi an". */
export const stateIsLoaded = () => loadedNow;

/** Loads state, settings and groups, opens the chat from the link or the main Orbi, then goes live. */
export async function boot() {
  initFoundation();
  store.subscribe((state, previous) => { if (state.connected !== previous.connected) showConnection(); });
  showConnection();
  const [serverState, groups, appSettings] = await Promise.all([api('state', 'GET', undefined, true), api('groups', 'GET', undefined, true), api('settings', 'GET', undefined, true).catch(() => null)]);
  if (appSettings) applyAppSettings(appSettings);
  loadedNow = true; // before the set: its subscribers already see the loaded state
  store.set({ serverState, bots: serverState.bots, groups });
  markLoaded();
  startEvents();
  const first = chatFromHash() || fallbackChat(), opened = location.hash;
  if (first) await selectChat(first.type, first.id);
  if (router.read(opened).kind === 'pair') { history.replaceState(null, '', opened); window.dispatchEvent(new CustomEvent('orbit:route')); } // selectChat wrote the chat's hash: the pair page stays
  window.addEventListener('hashchange', () => { if (router.read().kind === 'pair') return; const next = chatFromHash(); if (next) selectChat(next.type, next.id); });
}
