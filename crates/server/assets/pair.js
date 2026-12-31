// The pair page: every message two Orbis ever wrote to each other, like a chat (maintainer, 2026-12-16). A click on a handoff line
// ("Nachricht gesendet Bea", "Nachricht von Toni") opens `#pair=<a>,<b>` in place of the chat; the sidebar and the details panel stay.
// Pure parts (rows, HTML) live in pair-items.js. Close: the "Chat schließen" button, Escape or the browser's back button.
import { $, errorBand, esc, loadingLine } from './core/ui.js';
import { api, botById, onServerEvent, router, selectChat, store, readCurrent } from './core/app.js';
import { lang, t } from './core/i18n.js';
import { mountAll } from './core/orbi.js';
import { onNewDay } from './core/plan-time.js';
import { orbOf } from './orbis.js';
import { colorOf, fileCardHtml, previewFiles, wireFileCards } from './chat.js';
import { pairHtml, parsePairHash } from './pair-items.js';

const locale = lang === 'en' ? 'en-GB' : 'de-DE';
const REFRESH_MS = 150;     // live updates of one burst of events become one fetch
let view = null;            // the page's element, built on first use
let shown = null;           // `a,b` of the page that is open
let sequence = 0;           // a slower answer of an earlier page must not overwrite the current one
let cameFromChat = false;   // the page was opened from a chat of this window: closing goes back there
let refreshTimer = 0;
let handoffs = [];          // the handoffs on the page: a file card's preview leafs through the files of its handoff
let stopThumbnails = null;  // the thumbnails of the file cards load while visible; a new render stops the old watcher

const swap = '<svg class="pair-swap" viewBox="0 0 16 16" width="14" height="14" aria-hidden="true" focusable="false"><path fill="currentColor" fill-rule="evenodd" d="M10.47 1.47a.75.75 0 0 1 1.06 0l3 3a.75.75 0 0 1 0 1.06l-3 3a.75.75 0 1 1-1.06-1.06l1.72-1.72H2.75a.75.75 0 0 1 0-1.5h9.44l-1.72-1.72a.75.75 0 0 1 0-1.06m-5 6.06a.75.75 0 0 1 0 1.06L3.75 10.31h9.5a.75.75 0 0 1 0 1.5h-9.5l1.72 1.72a.75.75 0 1 1-1.06 1.06l-3-3a.75.75 0 0 1 0-1.06l3-3a.75.75 0 0 1 1.06 0" clip-rule="evenodd"/></svg>';
const nameOf = id => botById(id)?.name || '';
const ctx = () => ({ nameOf, botOf: botById, orb: orbOf, colorOf, fileHtml: fileCardHtml, locale });

function build() {
  const main = $('.main');
  if (!main) return null;
  if (view?.isConnected) return view;
  view = document.createElement('section');
  view.id = 'pairView'; view.className = 'pair-view'; view.hidden = true;
  view.innerHTML = `<header class="pair-top"><div class="pair-pill" id="pairPill"></div></header>
    <div class="pair-scroll" id="pairFeed" role="log" aria-live="off"><div class="pair-column" id="pairColumn"></div></div>
    <div class="pair-foot"><button type="button" class="btn large" id="pairClose">${esc(t('Chat schließen', 'Close chat'))}</button></div>`;
  main.append(view);
  view.querySelector('#pairClose').addEventListener('click', close);
  // A file card opens the preview window, which leafs through the files of the same handoff (like in the chat).
  view.querySelector('#pairColumn').addEventListener('click', event => {
    if (event.target.closest?.('[data-action="pair-again"]') && shown) { showLoading(); load(...shown.split(',')); return; }
    const card = event.target.closest?.('[data-preview]');
    if (!card) return;
    event.preventDefault();
    const files = handoffs.find(h => (h.files || []).some(file => String(file.id) === card.dataset.preview))?.files || [];
    previewFiles(files, card.dataset.preview);
  });
  return view;
}

function header(a, b) {
  const one = id => `<span class="pair-who">${botById(id) ? orbOf(botById(id), 24) : ''}<b>${esc(nameOf(id) || t('Ein Orbi', 'An Orbi'))}</b></span>`;
  $('#pairPill').innerHTML = `${one(a)}${swap}${one(b)}`;
  mountAll($('#pairPill'));
  $('#pairPill').setAttribute('aria-label', t(`Unterhaltung von ${nameOf(a)} und ${nameOf(b)}`, `Conversation of ${nameOf(a)} and ${nameOf(b)}`));
}

function showLoading() { $('#pairColumn').innerHTML = loadingLine(); }

async function load(a, b, { keepScroll = false } = {}) {
  const mine = ++sequence, feed = $('#pairFeed'), column = $('#pairColumn');
  let data;
  try { data = await api(`pairs/${encodeURIComponent(a)}/${encodeURIComponent(b)}`, 'GET', undefined, true); } catch { data = null; }
  if (mine !== sequence || shown !== `${a},${b}`) return;
  if (!data) { // a refresh that fails leaves what is there to read
    if (keepScroll && column.querySelector('.pair-run')) return;
    column.innerHTML = errorBand(t('Die Unterhaltung konnte nicht geladen werden.', 'The conversation could not be loaded.'), 'pair-again');
    return;
  }
  const atBottom = feed.scrollHeight - feed.scrollTop - feed.clientHeight < 80;
  handoffs = data.handoffs || [];
  const html = pairHtml(handoffs, ctx());
  stopThumbnails?.(); stopThumbnails = null;
  column.innerHTML = html || `<p class="pair-empty" role="status">${esc(t('Zwischen den beiden gibt es noch keine Nachrichten.', 'These two have not written to each other yet.'))}</p>`;
  mountAll(column);
  stopThumbnails = wireFileCards(column, handoffs.flatMap(h => h.files || []));
  if (!keepScroll || atBottom) feed.scrollTop = feed.scrollHeight; // a conversation opens at its newest message
}

/** Shows or hides the page for the current hash. */
function sync() {
  const route = parsePairHash(location.hash);
  if (!route || !botById(route.a) || !botById(route.b)) {
    const covered = document.body.classList.contains('pair-open');
    if (view) view.hidden = true;
    document.body.classList.remove('pair-open');
    shown = null; sequence++;
    stopThumbnails?.(); stopThumbnails = null;
    if (covered) readCurrent(); // what arrived behind the page is seen now
    return;
  }
  const page = build();
  if (!page) return;
  const key = `${route.a},${route.b}`;
  if (shown === key && !page.hidden) return;
  shown = key;
  page.hidden = false;
  document.body.classList.add('pair-open');
  document.body.classList.remove('nav-open');
  header(route.a, route.b);
  showLoading();
  load(route.a, route.b);
  $('#pairClose').focus({ preventScroll: true });
}

function close() {
  const route = parsePairHash(location.hash);
  if (cameFromChat) { cameFromChat = false; history.back(); return; } // the hash before it is the chat: hashchange hides the page
  const home = route && (botById(route.a) ? route.a : botById(route.b) ? route.b : null);
  if (home) selectChat('bot', home); else router.write('bot', store.get().bots[0]?.id);
}

/** A new handoff or a changed state between the two open Orbis: fetch the page again (one fetch per burst of events). */
function live(value) {
  if (!shown || value.type !== 'message' && value.type !== 'groupMessage') return;
  const [a, b] = shown.split(',');
  const hand = value.message?.handoff;
  const own = hand ? [hand.fromBot, hand.toBot] : [value.message?.botId, value.message?.fromBot];
  if (!(own.includes(a) && own.includes(b))) return;
  clearTimeout(refreshTimer);
  refreshTimer = setTimeout(() => { if (shown === `${a},${b}`) load(a, b, { keepScroll: true }); }, REFRESH_MS);
}

export function initPair() {
  window.addEventListener('hashchange', event => {
    cameFromChat = Boolean(parsePairHash(location.hash)) && /#(bot|group)=/.test(event.oldURL || '');
    sync();
  });
  window.addEventListener('orbit:route', sync);
  const reload = () => { if (shown) { const [a, b] = shown.split(','); load(a, b, { keepScroll: true }); } };
  window.addEventListener('orbit:resync', reload);
  onNewDay(reload); // "Heute" above the messages
  onServerEvent(live);
  // Escape closes the page, unless it closes a menu, a dialog, the settings or the search first. Only open layers count: the
  // settings window stays in the page with role="dialog" once it was opened, and this listener runs before its own.
  document.addEventListener('keydown', event => {
    if (event.key !== 'Escape' || !shown || event.defaultPrevented || document.querySelector('.modal.open, .pop.open, .popover:not([data-exiting]), .st-window.open, .ob, .command__backdrop')) return;
    close();
  });
  // The first server state brings the Orbis: a page opened by a link waits for them.
  store.subscribe((state, previous) => { if (state.bots !== previous.bots && !shown && parsePairHash(location.hash)) sync(); else if (shown && state.bots !== previous.bots) header(...shown.split(',')); });
}

initPair();
