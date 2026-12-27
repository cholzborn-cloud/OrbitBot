// Settings → Plugins (Figma 05.05–05.07, 05.13–05.16): Composio plugins and own MCP servers.
// One click connects (POST …/connect) for everyone, then waits for the browser sign-in and polls
// the status. The detail page shows accounts and tools; every Orbi may use a connected plugin.
import { api, onThisMac, toast } from './core/app.js';
import { $, closeButton, esc, closePops, confirmDialog, statusText, filterChips, germanError, loadingRing, searchFieldHtml } from './core/ui.js';
import { closeMenuAt, moveMenuAnchor, openContextMenu, openMenuAnchor } from './core/context-menu.js';
import { brandLogo, svg } from './core/icons.js';
import { t } from './core/i18n.js';

const POLL_MS = 3000;
const WAIT_MAX_MS = 10 * 60 * 1000;
const ACTIONS_SHOWN = 20;
const ACCOUNT_STATUS = { ACTIVE: t('Aktiv', 'Active'), INITIATED: t('Anmeldung offen', 'Sign-in pending'), INITIALIZING: t('Wird eingerichtet', 'Being set up'), EXPIRED: t('Abgelaufen', 'Expired'), FAILED: t('Fehlgeschlagen', 'Failed'), INACTIVE: t('Ausgeschaltet', 'Turned off'), DISABLED: t('Ausgeschaltet', 'Turned off') };
const UNKNOWN = t('Unbekannt', 'Unknown');
// Keep the API's category IDs in requests, even when the labels are English.
const categoryLabel = value => t(value, ({ Nachrichten: 'Messages', Planung: 'Planning', Dateien: 'Files', Wissen: 'Knowledge', Entwicklung: 'Development', Musik: 'Music', 'Geschäft': 'Business', Finanzen: 'Finance', Weitere: 'More' })[value] || value);

const S = {
  view: 'list', slug: null, kind: null, tab: 'all', q: '', category: 'Alle',
  configured: null, categories: [],
  list: [], loaded: false, loading: false, error: '',
  // The whole store, kept for as long as the app is open: it shows at once on every visit.
  catalog: null, catalogConfigured: null,
  detail: null, actions: null, rules: [], actionsError: '', detailError: '', allActions: false,
  busy: new Set(), rowErrors: {}, failed: {}, pending: null, notice: '',
};
let root = null;
let listSeq = 0;
let actionsSeq = 0, detailSeq = 0;
let searchTimer = 0;
let pollTimer = 0;
let listScroll = 0;
let listAnchor = null; // {key, top}: the row that was first on screen when a detail page opened
// Only the rows near the screen are in the page; more follow while you scroll. The list and its rows outlive a detail page
// and a change of page, so coming back costs nothing.
const CHUNK = 100;
let listElement = null;
let moreSeen = null;

const enc = encodeURIComponent;
const isConnected = plugin => plugin?.connectionStatus === 'connected';
const scroller = () => root?.closest('.st-scroll');
const mounted = () => !!root?.isConnected;
// An own server may carry the name of an app: `kind` ('app' or 'mcp') says which one, without it the first fits.
const isKind = (item, kind) => !kind || !!item.custom === (kind === 'mcp');
const findPlugin = (slug, kind = 'app') => {
  const fits = item => item.slug === slug && isKind(item, kind);
  return S.list.find(fits) || S.catalog?.find(fits) || (S.detail && fits(S.detail) ? S.detail : null);
};
const kindQuery = () => S.kind ? `?kind=${S.kind}` : '';
const nameOf = slug => findPlugin(slug)?.name || slug;


/** Opens a sign-in link outside the app: the Mac app sends new windows to the browser. */
function openExternal(url) {
  if (!/^https:\/\//i.test(url || '')) return;
  window.open(url, '_blank', 'noopener,noreferrer');
}

// ---------------------------------------------------------------- small pieces (Figma building blocks)

function logo(plugin, size = 'small') {
  const letter = esc((plugin.name || plugin.slug || '?').trim().charAt(0).toUpperCase());
  const image = plugin.logoUrl && /^https:\/\//i.test(plugin.logoUrl) ? `<img src="${esc(plugin.logoUrl)}" alt="" loading="lazy" referrerpolicy="no-referrer">` : '';
  // The six Figma services use the exact Figma logo; others the Composio logo or a letter.
  const brand = plugin.custom ? '' : brandLogo(plugin.slug, size === 'large' ? 42 : 24);
  const inner = plugin.custom ? svg('plug', size === 'large' ? 32 : 20) : brand || image || `<b>${letter}</b>`;
  return `<span class="pl-logo pl-logo-${size}" data-letter="${letter}" aria-hidden="true">${inner}</span>`;
}

const section = (title, body, extra = '') => `<section class="st-section" ${extra}>${title ? `<h2>${esc(title)}</h2>` : ''}${body}</section>`;
const listRow = ({ title, text = '', end = '', lead = '', cls = '', tag = 'div', attrs = '' }) => `<${tag} class="st-row ${cls}" ${attrs}>${lead}<span class="st-text"><b>${esc(title)}</b>${text ? `<small>${esc(text)}</small>` : ''}</span>${end ? `<span class="st-end">${end}</span>` : ''}</${tag}>`;
/** One wait state for every loading list: the shared ring and a line of text (no shimmering placeholders). */
const isWaiting = text => `<div class="card"><p class="st-load" role="status">${loadingRing()}${text}</p></div>`;
export const errorBand = (text, retry = '', dismiss = '') => `<div class="st-error" role="alert">${svg('alert', 16)}<span>${esc(text)}</span>${retry ? `<button type="button" class="btn small" data-action="${retry}">${t('Erneut versuchen', 'Try again')}</button>` : ''}${dismiss ? closeButton({ label: t('Hinweis schließen', 'Close notice'), attrs: `data-action="${dismiss}"`, small: true }) : ''}</div>`;
const spinner = loadingRing(14);

function connectControl(plugin) {
  if (plugin.custom || isConnected(plugin)) return statusText('ok', t('Verbunden', 'Connected'));
  if (plugin.noAuth) return statusText('ok', t('Bereit', 'Ready'));
  const busy = S.busy.has(plugin.slug) || S.pending?.slug === plugin.slug;
  return `<button type="button" class="btn small pl-connect" data-connect="${esc(plugin.slug)}" aria-label="${esc(t(`${plugin.name} verbinden`, `Connect ${plugin.name}`))}" ${busy ? 'disabled aria-busy="true"' : ''}>${busy ? spinner : t('Verbinden', 'Connect')}</button>`;
}

/** Own MCP servers may carry the name of an app: kind and slug together name a row. */
const keyOf = plugin => `${plugin.custom ? 'mcp' : 'app'}:${plugin.slug}`;

/** A store row: the whole row opens the detail, the control on the right stays clickable. */
function row(plugin, text, end) {
  const error = plugin.custom ? '' : S.rowErrors[plugin.slug];
  return `<div class="st-row pl-row" data-row="${esc(plugin.slug)}" data-key="${esc(keyOf(plugin))}"><button type="button" class="pl-open" data-open="${esc(plugin.slug)}" data-kind="${plugin.custom ? 'mcp' : 'app'}" aria-label="${t(`${esc(plugin.name)} öffnen`, `Open ${esc(plugin.name)}`)}"></button>${logo(plugin)}<span class="st-text"><b>${esc(plugin.name)}</b>${text ? `<small>${esc(text)}</small>` : ''}${error ? `<small class="pl-row-error" role="alert">${esc(error)}</small>` : ''}</span><span class="st-end">${end}</span></div>`;
}

function waitHint(slug) {
  const pending = S.pending;
  if (!pending || (slug && pending.slug !== slug)) return '';
  return `<div class="st-hint pl-wait orbit-entry" role="status">${spinner}<span class="st-text"><b>${t('Wartet auf dich im Browser …', 'Waiting for you in the browser …')}</b><small>${esc(nameOf(pending.slug))} · ${t('OrbitBot macht hier automatisch weiter.', 'OrbitBot carries on here automatically.')}</small></span>${/^https:\/\//i.test(pending.url || '') ? `<a class="btn small quiet" href="${esc(pending.url)}" target="_blank" rel="noopener noreferrer">${t('Erneut öffnen', 'Open again')}</a>` : ''}<button type="button" class="btn small" data-action="cancel-wait">${t('Abbrechen', 'Cancel')}</button></div>`;
}

const notice = () => S.notice ? `<div class="st-hint pl-success orbit-entry" role="status">${svg('checkc', 16)}<p>${esc(S.notice)}</p></div>` : '';

// ---------------------------------------------------------------- list

let embedded = false; // inside Einstellungen → Plugins: no own page title

/** Composio is not set up: the store has no catalogue, so search and categories would do nothing. */
const composioMissing = () => S.tab === 'all' && S.configured === false;

function renderHead() {
  if (S.tab === 'verbunden') return ''; // a short list: no search, no categories
  if (!S.configured) return embedded ? '' : '<h1>Plugins</h1>';
  const search = searchFieldHtml({ id: 'plSearch', value: S.q, placeholder: t('Plugins suchen', 'Search plugins'), label: t('Plugins suchen', 'Search plugins') });
  return `${embedded ? '' : '<h1>Plugins</h1>'}<header class="pl-header">${search}</header><div class="pl-category-slot"></div>`;
}

/** The store list: its frame only. The rows live in it and are patched one by one (syncList). */
function renderAll() {
  if (composioMissing() && !S.loading && !S.error) {
    // The page owns the inline setup, outside the store's frequent repaints.
    const own = (S.catalog || []).filter(plugin => plugin.custom);
    const rows = own.map(plugin => row(plugin, t('Eigene Verbindung', 'Own connection'), connectControl(plugin))).join('');
    return rows ? section(t('Eigene MCP-Server', 'Your MCP servers'), `<div class="card">${rows}</div>`, 'data-anchor="plugins"') : '';
  }
  if (!S.catalog) listElement = null; // another key, another store
  if (!S.catalog) return S.error ? errorBand(S.error, 'retry') : isWaiting(t('Plugins werden geladen …', 'Loading plugins …'));
  return `${S.error ? errorBand(S.error, 'retry') : ''}${section('', '<div class="card pl-list"></div><div class="card pl-empty" hidden></div><div class="pl-end" aria-hidden="true"></div>', 'data-anchor="plugins"')}`;
}

const rowHtml = plugin => row(plugin, plugin.custom ? t('Eigene Verbindung', 'Own connection') : plugin.description, connectControl(plugin));
const fitsFilter = plugin => (S.category === 'Alle' || plugin.category === S.category)
  && (!S.q || `${plugin.name}\n${plugin.slug}\n${plugin.description || ''}`.toLowerCase().includes(S.q.toLowerCase()));

/** The order on screen. At the top the server's order wins; further down nothing that is there moves, and new apps slip in
 *  behind the app they follow. */
function listOrder(list, atTop) {
  const shown = [...list.children].map(element => element.dataset.key);
  if (atTop || !shown.length) return S.catalog;
  const byKey = new Map(S.catalog.map(plugin => [keyOf(plugin), plugin]));
  const after = new Map();
  let previous = '';
  const have = new Set(shown);
  for (const plugin of S.catalog) {
    const key = keyOf(plugin);
    if (!have.has(key)) after.set(previous, [...(after.get(previous) || []), plugin]);
    previous = key;
  }
  const out = [];
  // A loop, not a call per row: hundreds of new apps may follow one another.
  const add = first => {
    const stack = [...first].reverse();
    while (stack.length) {
      const plugin = stack.pop();
      out.push(plugin);
      const next = after.get(keyOf(plugin)) || [];
      for (let index = next.length - 1; index >= 0; index--) stack.push(next[index]);
    }
  };
  add(after.get('') || []);
  for (const key of shown) { const plugin = byKey.get(key); if (plugin) add([plugin]); }
  return out;
}

/** The row that is first on screen, and where it stands (null at the top). Looked for by halves: asking all
 *  rows would lay all of them out. */
function firstRow(view, list) {
  if (!view || !list || view.scrollTop < 8) return null;
  const edge = view.getBoundingClientRect().top;
  const rows = list.children;
  let low = 0, high = rows.length - 1;
  while (low < high) {
    const middle = (low + high) >> 1;
    if (rows[middle].getBoundingClientRect().bottom > edge) high = middle; else low = middle + 1;
  }
  const box = rows[low]?.getBoundingClientRect();
  return box && box.bottom > edge ? { key: rows[low].dataset.key, top: box.top } : null;
}

/** Brings the rows up to date without rebuilding them, so search, focus and the place in the list stay. */
function syncList(held) {
  let list = root.querySelector('.pl-list');
  if (!list || !S.catalog) return;
  if (listElement && list !== listElement) { list.replaceWith(listElement); list = listElement; }
  listElement = list;
  list._rows ||= new Map();
  const rows = list._rows;
  const view = scroller();
  const filter = `${S.q}|${S.category}`;
  const same = list._filter === filter;
  if (!same) { list._filter = filter; list._limit = CHUNK; }
  const atTop = !view || view.scrollTop < 8;
  // A rebuilt or moved row drops the focus on it: remember the control, and give it to its successor.
  const active = list.contains(document.activeElement) ? document.activeElement : null;
  const holder = active && { key: active.closest('[data-key]')?.dataset.key, control: controlSelector(active) };
  // Whatever is first on screen stays where it is; a caller that changes the page above the list looked before that.
  const anchor = same ? held ?? firstRow(view, list) : null;
  const fitting = (same ? listOrder(list, atTop) : S.catalog).filter(fitsFilter);
  const order = fitting.slice(0, list._limit);
  const fresh = [];
  for (const plugin of order) {
    const html = rowHtml(plugin);
    if (rows.get(keyOf(plugin))?._html !== html) fresh.push([keyOf(plugin), html]);
  }
  if (fresh.length) {
    const template = document.createElement('template');
    template.innerHTML = fresh.map(([, html]) => html).join('');
    [...template.content.children].forEach((element, index) => {
      const [key, html] = fresh[index];
      element._html = html;
      rows.get(key)?.replaceWith(element);
      rows.set(key, element);
    });
  }
  const wanted = new Set(order.map(plugin => rows.get(keyOf(plugin))));
  for (const element of [...list.children]) if (!wanted.has(element)) element.remove();
  let next = list.firstElementChild;
  for (const element of wanted) {
    if (element === next) next = next.nextElementSibling;
    else list.insertBefore(element, next);
  }
  list.hidden = !order.length;
  const empty = root.querySelector('.pl-empty');
  empty.hidden = !!order.length;
  if (!order.length) empty.innerHTML = listRow({ title: S.q ? t(`Für „${S.q}“ gibt es kein Plugin.`, `There is no plugin for “${S.q}”.`) : S.category !== 'Alle' ? t(`In „${S.category}“ gibt es noch keine Plugins.`, `There are no plugins in “${categoryLabel(S.category)}” yet.`) : t('Keine Plugins gefunden.', 'No plugins found.') });
  if (holder?.control && document.activeElement !== active) rows.get(holder.key)?.querySelector(holder.control)?.focus({ preventScroll: true });
  const at = anchor && rows.get(anchor.key);
  if (at?.isConnected) view.scrollTop += at.getBoundingClientRect().top - anchor.top;
  watchEnd(view, root.querySelector('.pl-end'), fitting.length > order.length);
}

/** Puts the next rows below as the end of the list comes near. */
function watchEnd(view, end, more) {
  moreSeen?.disconnect();
  moreSeen = null;
  if (!more || !view || !end) return;
  moreSeen = new IntersectionObserver(entries => {
    if (!entries.some(entry => entry.isIntersecting) || !listElement?.isConnected) return;
    listElement._limit += CHUNK;
    syncList();
  }, { root: view, rootMargin: '0px 0px 1200px 0px' });
  moreSeen.observe(end);
}

function renderConnected() {
  let body;
  if (S.loading && !S.loaded) body = isWaiting(t('Plugins werden geladen …', 'Loading plugins …'));
  else if (S.error) body = errorBand(S.error, 'retry');
  else if (S.list.length) {
    body = `<div class="card">${S.list.map(plugin => row(plugin, plugin.description, `<button type="button" class="btn small danger" data-disconnect-plugin="${esc(plugin.slug)}">${t('Trennen', 'Disconnect')}</button>${svg('chevr', 16)}`)).join('')}</div>`;
  } else body = `<div class="card">${listRow({ title: t('Noch kein Konto verbunden.', 'No account connected yet.'), text: t('Apps wie Gmail verbindest du unter „Plugins“.', 'Connect apps like Gmail under “Plugins”.') })}</div>`;
  return section(t('Verbundene Konten', 'Connected accounts'), body);
}

function renderListBody() {
  if (S.tab !== 'all') return notice() + waitHint() + renderConnected();
  // The error of the store stands in the notices, so a later one does not rebuild the list.
  return `<div class="pl-notices">${notice()}${waitHint()}</div>${renderAll()}`;
}

function takeCatalog(data) {
  S.configured = S.catalogConfigured = !!data.composioConfigured;
  S.categories = data.categories || S.categories;
  // Composio itself is the service, not a plugin.
  S.catalog = (data.plugins || []).filter(item => String(item.slug).toLowerCase() !== 'composio');
}

/** The store: what the server has stored at once, then what Composio has now. */
async function loadCatalog(seq) {
  if (!S.catalog) {
    try {
      const stored = await api('plugins?all=1&known=1', 'GET', undefined, true);
      if (seq !== listSeq) return;
      if (stored.known !== false) { takeCatalog(stored); paint(); }
      else S.categories = stored.categories || S.categories;
    } catch { /* the live answer below says what is wrong */ }
  }
  const data = await api('plugins?all=1', 'GET', undefined, true);
  if (seq === listSeq) takeCatalog(data);
}

async function loadList() {
  const seq = ++listSeq;
  S.loading = true; S.error = '';
  paint();
  try {
    if (S.tab === 'verbunden') {
      const params = new URLSearchParams();
      if (S.q) params.set('q', S.q);
      params.set('connected', '1');
      const data = await api(`plugins?${params}`, 'GET', undefined, true);
      if (seq !== listSeq) return;
      S.configured = !!data.composioConfigured;
      S.categories = data.categories || S.categories;
      // Own MCP servers have their own list there (providers.js).
      S.list = (data.plugins || []).filter(item => !item.custom && String(item.slug).toLowerCase() !== 'composio');
      S.loaded = true; // a reload keeps what is shown, so nothing below it jumps
    } else {
      await loadCatalog(seq);
      if (seq !== listSeq) return;
      if (composioMissing()) { S.q = ''; S.category = 'Alle'; } // a stale search must not hide local servers
    }
  } catch (error) {
    if (seq !== listSeq) return;
    S.error = germanError(error);
  } finally {
    if (seq === listSeq) { S.loading = false; paint(); }
  }
}

const reloadList = () => loadList();

// ---------------------------------------------------------------- detail

function actionIcon(slug, action) {
  const text = `${action.id || ''} ${action.label || ''}`.toLowerCase();
  if (/search|such|find/.test(text)) return 'search';
  if (/(^|[\s_])(get|read|fetch)([\s_]|$)|lesen/.test(text)) return /mail|gmail|outlook/.test(slug) ? 'mail' : 'file';
  if (/(^|[\s_])list([\s_]|$)|anzeigen/.test(text)) return 'folder';
  if (/create|draft|write|compose|send|post|add|insert|schreiben/.test(text)) return 'pen';
  return action.readOnly ? 'search' : 'wrench';
}

/** The tool name the approval rules see (`mcp__composio__GMAIL_SEND_EMAIL`, lower case). */
const toolKey = (entry, action) => `mcp__${entry.custom ? entry.slug : 'composio'}__${action.id}`.toLowerCase();
const ownRules = (entry, action) => S.rules.filter(rule => rule.mode === 'ask' && !rule.botId && (rule.contains || '').toLowerCase() === toolKey(entry, action));

function statusLine(entry, connected, active) {
  const alias = active.length === 1 ? active[0].alias || active[0].wordId : '';
  if (entry.custom) return statusText('ok', t('Eigene Verbindung', 'Own connection'));
  if (entry.noAuth) return statusText('ok', t('Braucht keine Anmeldung', 'Needs no sign-in'));
  if (connected) return statusText('ok', active.length > 1 ? t(`Verbunden mit ${active.length} Konten`, `Connected with ${active.length} accounts`) : alias ? t(`Verbunden als ${alias}`, `Connected as ${alias}`) : t('Verbunden', 'Connected'));
  if (S.failed[entry.slug] || (!active.length && (entry.accounts || []).some?.(account => account.status === 'FAILED'))) return `<span class="status"><span class="status-dot pl-dot-error" aria-hidden="true"></span>${t('Fehlgeschlagen', 'Failed')}</span>`;
  return statusText('off', t('Nicht verbunden', 'Not connected'));
}

function renderDetailBody() {
  const entry = S.detail;
  const back = `<button type="button" class="pl-back" data-action="back">${svg('chevl', 16)}${S.tab === 'verbunden' ? t('Verbunden', 'Connected') : 'Plugins'}</button>`;
  if (!entry) return back + (S.detailError ? errorBand(S.detailError, 'detail-retry') : `<div class="pl-detail-header">${logo({ name: S.slug, slug: S.slug }, 'large')}<span class="st-text"><b>${esc(findPlugin(S.slug, S.kind)?.name || S.slug)}</b></span></div>${isWaiting(t('Wird geladen …', 'Loading …'))}`);
  const accounts = Array.isArray(entry.accounts) ? entry.accounts : [];
  const active = accounts.filter(account => account.status === 'ACTIVE');
  const connected = entry.custom || entry.noAuth || isConnected(entry) || active.length > 0;
  const waiting = !entry.custom && S.pending?.slug === entry.slug;
  const busy = S.busy.has(entry.slug);
  const button = entry.custom ? `<button type="button" class="btn danger quiet" data-action="remove-server">${t('Entfernen', 'Remove')}</button>`
    : entry.noAuth ? ''
      : connected ? `<button type="button" class="btn danger quiet" data-action="disconnect" ${busy ? 'disabled' : ''}>${t('Trennen', 'Disconnect')}</button>`
        : `<button type="button" class="btn primary" data-connect="${esc(entry.slug)}" ${busy || waiting ? 'disabled aria-busy="true"' : ''}>${busy || waiting ? spinner : t('Verbinden', 'Connect')}</button>`;
  const description = entry.custom ? (entry.url ? t('Eigene Verbindung über eine Internetadresse', 'Own connection through a web address') : onThisMac() ? t('Eigene Verbindung als Programm auf deinem Mac', 'Own connection as a program on your Mac') : t('Eigene Verbindung als Programm auf dem Server', 'Own connection as a program on the server')) : entry.description;
  const error = S.rowErrors[entry.slug];

  const accountRows = entry.custom || entry.noAuth ? '' : section(t('Konten', 'Accounts'), `<div class="card">${accounts.length
    ? accounts.map((account, index) => listRow({ lead: svg('user', 16), title: account.alias || account.wordId || t(`Konto ${index + 1}`, `Account ${index + 1}`), text: ACCOUNT_STATUS[account.status] || UNKNOWN, end: `${statusText(account.status === 'ACTIVE' ? 'ok' : 'off', ACCOUNT_STATUS[account.status] || UNKNOWN)}<button type="button" class="btn small danger" data-disconnect-account="${esc(account.id)}">${t('Trennen', 'Disconnect')}</button>` })).join('')
    : listRow({ lead: svg('user', 16), title: t('Noch kein Konto verbunden', 'No account connected yet'), text: t('Beim Verbinden meldest du dich im Browser an.', 'When connecting, you sign in in the browser.') })}${listRow({ tag: 'button', attrs: `type="button" data-action="connect-more" ${busy || waiting ? 'disabled' : ''}`, lead: svg('plus', 16), title: t('Weiteres Konto verbinden', 'Connect another account') })}</div>`);

  const toolsState = S.actionsError ? S.actionsError : S.actions ? t(`${S.actions.length} ${S.actions.length === 1 ? 'Aktion' : 'Aktionen'} gefunden`, `${S.actions.length} ${S.actions.length === 1 ? 'action' : 'actions'} found`) : t('Wird geprüft …', 'Checking …');
  const guide = entry.authGuideUrl && /^https:\/\//i.test(entry.authGuideUrl) ? listRow({ tag: 'a', attrs: `href="${esc(entry.authGuideUrl)}" target="_blank" rel="noopener noreferrer"`, lead: svg('book', 16), title: t('Anleitung des Anbieters', "Provider's guide"), end: svg('chevr', 16) }) : '';
  const setupRows = section(t('Einrichtung', 'Setup'), `<div class="card">${listRow({ lead: svg('wrench', 16), title: t('Aktionen', 'Actions'), text: toolsState, end: connected ? statusText('ok', t('Verbunden', 'Connected')) : statusText('off', t('Offen', 'Open')) })}${guide}</div>`);

  let tools;
  if (S.actionsError) tools = `<div class="card">${listRow({ lead: svg('wrench', 16), title: t('Aktionen nicht verfügbar', 'Actions not available'), text: S.actionsError })}</div>`;
  else if (!S.actions) tools = isWaiting(t('Aktionen werden geladen …', 'Loading actions …'));
  else if (!S.actions.length) tools = `<div class="card">${listRow({ lead: svg('wrench', 16), title: t('Keine Aktionen gefunden.', 'No actions found.') })}</div>`;
  else {
    const shown = S.allActions ? S.actions : S.actions.slice(0, ACTIONS_SHOWN);
    tools = `<div class="card">${shown.map(action => listRow({
      lead: svg(actionIcon(entry.slug, action), 16), title: action.label || t('Aktion', 'Action'), text: action.readOnly ? t('Liest nur', 'Read only') : t('Kann etwas ändern', 'Can change things'),
      end: `<button type="button" class="pl-access" data-access="${esc(action.id)}" aria-haspopup="menu" aria-label="${esc(action.label || t('Aktion', 'Action'))}: ${action.access === 'allowed' ? t('Erlaubt', 'Allowed') : t('Zuerst fragen', 'Ask first')}">${action.access === 'allowed' ? t('Erlaubt', 'Allowed') : t('Zuerst fragen', 'Ask first')}${svg('chevd', 16)}</button>`,
    })).join('')}${S.actions.length > ACTIONS_SHOWN ? listRow({ tag: 'button', attrs: 'type="button" data-action="all-actions"', lead: svg(S.allActions ? 'chevu' : 'chevd', 16), title: S.allActions ? t('Weniger anzeigen', 'Show fewer') : t(`Alle ${S.actions.length} anzeigen`, `Show all ${S.actions.length}`) }) : ''}</div><p class="st-hint-text">${t('Wie oft ein Orbi vor Riskantem fragt, stellst du im Chat unter „+“ ein. Soll eine App immer fragen, trag sie in den Einstellungen unter Freigaben als Ausnahme ein.', 'How often an Orbi asks before risky steps is set in its chat, under “+”. To make an app always ask, add it as an exception in the settings, under Approvals.')}</p>`;
  }

  return back + `<div class="pl-detail-header">${logo(entry, 'large')}<span class="st-text"><h1>${esc(entry.name)}</h1>${statusLine(entry, connected, active)}</span>${button}</div>`
    + (description ? `<p class="pl-description">${esc(description)}</p>` : '')
    + (error ? errorBand(error, '', 'dismiss-error') : '') + notice() + (entry.custom ? '' : waitHint(entry.slug))
    + accountRows + setupRows + section(t('Aktionen · was Orbis ohne Nachfrage dürfen', 'Actions · what Orbis may do without asking'), tools);
}

async function loadDetail(slug = S.slug) {
  const seq = ++detailSeq;
  S.detailError = '';
  paint();
  try {
    const entry = await api(`plugins/${enc(slug)}${kindQuery()}`, 'GET', undefined, true);
    if (seq !== detailSeq) return;
    S.detail = entry;
  } catch (error) {
    if (seq === detailSeq) S.detailError = germanError(error, undefined, nameOf(slug));
  }
  if (seq === detailSeq) paint();
}

async function loadActions(slug = S.slug) {
  const seq = ++actionsSeq; // its own number: reloading the detail (e.g. after Trennen) must not drop this answer
  try {
    const [result, rules] = await Promise.all([api(`plugins/${enc(slug)}/actions${kindQuery()}`, 'GET', undefined, true), api('approval-rules', 'GET', undefined, true).catch(() => [])]);
    if (seq !== actionsSeq || S.slug !== slug) return;
    S.actions = result.actions || [];
    S.rules = rules || [];
    S.actionsError = '';
  } catch (error) {
    if (seq === actionsSeq && S.slug === slug) S.actionsError = germanError(error, undefined, nameOf(slug));
  }
  if (seq === actionsSeq && S.slug === slug) paint();
}

export function openDetail(slug, kind = null) {
  if (S.view === 'list') {
    listScroll = scroller()?.scrollTop || 0;
    const list = root?.querySelector('.pl-list');
    listAnchor = firstRow(scroller(), list);
  }
  Object.assign(S, { view: 'detail', slug, kind, detail: null, actions: null, actionsError: '', allActions: false, notice: '' });
  delete S.rowErrors[slug];
  paint(true);
  if (scroller()) scroller().scrollTop = 0;
  root?.querySelector('.pl-back')?.focus({ preventScroll: true });
  loadDetail(slug);
  loadActions(slug);
}

function backToList() {
  const slug = S.slug, kind = S.kind;
  closePops();
  Object.assign(S, { view: 'list', slug: null, kind: null, detail: null, actions: null, notice: '' });
  detailSeq++; actionsSeq++;
  paint(true);
  if (scroller()) scroller().scrollTop = listScroll;
  const row = listAnchor && listElement?._rows?.get(listAnchor.key);
  if (row?.isConnected) scroller().scrollTop += row.getBoundingClientRect().top - listAnchor.top;
  root?.querySelector(`[data-open="${CSS.escape(slug || '')}"]${kind ? `[data-kind="${kind}"]` : ''}`)?.focus({ preventScroll: true });
  reloadList();
}

// ---------------------------------------------------------------- tool access menu (Erlaubt / Zuerst fragen)

/** "Zuerst fragen" adds an ask rule for this one tool; "Erlaubt" removes that rule again. Tools that
 *  OrbitBot asks for by risk (send, pay, delete) or by a broader rule cannot be allowed here. */
function openAccessMenu(anchor) {
  const entry = S.detail;
  const action = S.actions?.find(item => item.id === anchor.dataset.access);
  if (!entry || !action || closeMenuAt(anchor)) return;
  const removable = ownRules(entry, action);
  const allowed = action.access === 'allowed';
  const blocked = !allowed && !removable.length;
  openContextMenu(anchor, {
    items: [{ id: 'allowed', label: t('Erlaubt', 'Allowed'), disabled: blocked }, { id: 'ask', label: t('Zuerst fragen', 'Ask first') }],
    selectionMode: 'single', selectedKeys: [allowed ? 'allowed' : 'ask'], focus: 'first',
    label: t('Zugriff für diese Aktion', 'Access for this action'), onAction: choice => setAccess(action.id, choice),
    onMenuOpen: pop => {
      pop.id = 'plAccess'; pop.classList.add('pl-access-pop');
      if (blocked) pop.insertAdjacentHTML('beforeend', `<p class="pl-access-hint">${S.rules.some(rule => rule.mode === 'ask' && !rule.contains) ? t('Eine Ausnahme unter Einstellungen, Freigaben verlangt hier eine Rückfrage.', 'An exception under Settings, Approvals asks first here.') : t('Das gilt als riskant. Ob gefragt wird, bestimmt die Freigabe-Stufe des Orbis, im Chat unter „+“.', 'This counts as risky. Whether it asks depends on the Orbi’s approval mode, in its chat under “+”.')}</p>`);
    },
    onClose: () => $('#plAccess')?.removeAttribute('id'),
  });
}

async function setAccess(actionId, choice) {
  const entry = S.detail;
  const action = S.actions?.find(item => item.id === actionId);
  closePops();
  if (!entry || !action || (choice === 'allowed') === (action.access === 'allowed')) return;
  try {
    if (choice === 'ask') await api('approval-rules', 'POST', { reason: 'dauerhaft', mode: 'ask', contains: toolKey(entry, action) }, true);
    else await Promise.all(ownRules(entry, action).map(rule => api(`approval-rules/${rule.id}`, 'DELETE', undefined, true)));
    toast(choice === 'ask' ? t(`${action.label || action.id}: OrbitBot fragt jetzt immer`, `${action.label || action.id}: OrbitBot now always asks`) : t(`${action.label || action.id}: erlaubt`, `${action.label || action.id}: allowed`));
  } catch (error) {
    S.rowErrors[entry.slug] = germanError(error, undefined, entry.name);
  }
  await loadActions(entry.slug);
  root?.querySelector(`[data-access="${CSS.escape(actionId)}"]`)?.focus({ preventScroll: true });
}

// ---------------------------------------------------------------- one-click connect and waiting

async function connect(slug, additional = false) {
  const name = nameOf(slug);
  S.busy.add(slug);
  delete S.rowErrors[slug];
  delete S.failed[slug];
  S.notice = '';
  paint();
  try {
    const body = additional ? { additional: true } : {};
    const result = await api(`plugins/${enc(slug)}/connect`, 'POST', body, true);
    if (result.status === 'pending' && result.url) {
      openExternal(result.url);
      startWaiting(slug, result.accountId || null, result.url);
    } else {
      finished(slug, t(`${name} ist verbunden.`, `${name} is connected.`));
    }
  } catch (error) {
    S.rowErrors[slug] = germanError(error, undefined, name);
  } finally {
    S.busy.delete(slug);
    paint();
  }
}

function startWaiting(slug, accountId, url) {
  stopWaiting();
  S.pending = { slug, accountId, url, since: Date.now() };
  pollTimer = setInterval(() => { if (!document.hidden) checkPending(); }, POLL_MS); // a hidden window checks again on focus
  window.addEventListener('focus', checkPending);
  paint();
}

function stopWaiting() {
  clearInterval(pollTimer);
  window.removeEventListener('focus', checkPending);
  S.pending = null;
}

async function checkPending() {
  const pending = S.pending;
  if (!pending) return;
  if (Date.now() - pending.since > WAIT_MAX_MS) {
    stopWaiting();
    S.rowErrors[pending.slug] = t(`${nameOf(pending.slug)}: Die Anmeldung hat zu lange gedauert. Versuch es noch einmal.`, `${nameOf(pending.slug)}: The sign-in took too long. Try again.`);
    S.failed[pending.slug] = true;
    paint();
    return;
  }
  try {
    const query = pending.accountId ? `?accountId=${enc(pending.accountId)}` : '';
    const result = await api(`plugins/${enc(pending.slug)}/status${query}`, 'GET', undefined, true);
    if (S.pending !== pending) return;
    if (result.connectionStatus === 'connected') {
      stopWaiting();
      finished(pending.slug, t(`${nameOf(pending.slug)} ist verbunden.`, `${nameOf(pending.slug)} is connected.`));
    } else if (result.connectionStatus === 'failed') {
      stopWaiting();
      S.failed[pending.slug] = true;
      S.rowErrors[pending.slug] = t(`${nameOf(pending.slug)}: Die Anmeldung wurde abgebrochen. Versuch es noch einmal.`, `${nameOf(pending.slug)}: The sign-in was cancelled. Try again.`);
      if (S.view === 'detail' && S.slug === pending.slug) loadDetail(pending.slug);
      paint();
    }
  } catch { /* not finished yet; keep waiting */ }
}

function finished(slug, text) {
  // The row says "Verbunden" at once; the reload below asks Composio.
  const entry = S.catalog?.find(item => item.slug === slug && !item.custom);
  if (entry) entry.connectionStatus = 'connected';
  if (!mounted()) { toast(text); return; }
  S.notice = text;
  if (S.view === 'detail' && S.slug === slug) loadDetail(slug);
  else if (S.view === 'list') reloadList();
  paint();
}

// Existing own connections can still be removed here; adding new ones is not offered in the app.
async function removeServer() {
  const entry = S.detail;
  if (!entry?.custom || !await confirmDialog({ title: t(`${entry.name} entfernen?`, `Remove ${entry.name}?`), text: t('Deine Orbis können diese Verbindung danach nicht mehr nutzen. Ein Zugangsschlüssel dafür bleibt im Tresor, dort kannst du ihn löschen.', 'Your Orbis can no longer use this connection afterwards. An access key for it stays in the vault, you can delete it there.'), confirm: t('Entfernen', 'Remove'), danger: true })) return;
  try {
    await api(`mcp/${enc(entry.id)}`, 'DELETE', undefined, true);
    toast(t(`${entry.name} entfernt`, `${entry.name} removed`));
    backToList();
    root?.dispatchEvent(new CustomEvent('orbit:mcp-removed', { bubbles: true }));
  } catch (error) { S.rowErrors[entry.slug] = germanError(error, undefined, entry.name); paint(); }
}

/** The names of the mail routines that read these accounts (without ids: any account of the plugin). */
async function mailRoutines(slug, accountIds) {
  if (!['gmail', 'outlook'].includes(slug)) return [];
  try {
    const bots = await api('bots', 'GET', undefined, true);
    const lists = await Promise.all(bots.map(bot => api(`bots/${enc(bot.id)}/routines`, 'GET', undefined, true)));
    return lists.flat().filter(({ enabled, trigger }) => enabled && trigger?.kind === 'mail' && trigger.toolkit === slug && (!accountIds || accountIds.includes(trigger.accountId))).map(routine => routine.name);
  } catch { return []; } // the question itself is asked anyway
}

/** Disconnects all accounts of a plugin (detail head, connected list) or the given accounts. */
async function disconnect(slug, accountIds) {
  const name = nameOf(slug);
  const single = accountIds?.length === 1;
  const readers = await mailRoutines(slug, accountIds);
  const stops = readers.length ? t(` Diese Routinen lesen dort Mails und warten dann, bis du dasselbe Postfach wieder verbindest: ${readers.join(', ')}.`, ` These routines read mail there and then wait until you connect the same mailbox again: ${readers.join(', ')}.`) : '';
  const ok = await confirmDialog({
    title: single ? t('Konto trennen?', 'Disconnect account?') : t(`${name} trennen?`, `Disconnect ${name}?`),
    text: (single ? t(`Dieses ${name}-Konto wird getrennt. Berechtigungen beim Anbieter entziehst du dort selbst.`, `This ${name} account will be disconnected. You revoke permissions with the provider yourself.`) : t(`Alle verbundenen Konten werden getrennt. Berechtigungen beim Anbieter entziehst du dort selbst.`, `All connected accounts will be disconnected. You revoke permissions with the provider yourself.`)) + stops,
    confirm: t('Trennen', 'Disconnect'), danger: true,
  });
  if (!ok) return;
  S.busy.add(slug);
  paint();
  try {
    const result = await api(`plugins/${enc(slug)}/accounts`, 'DELETE', accountIds ? { accountIds } : undefined, true);
    if (result.failedIds?.length) S.rowErrors[slug] = t(`${result.failedIds.length === 1 ? 'Ein Konto ließ' : `${result.failedIds.length} Konten ließen`} sich nicht trennen. Versuch es noch einmal.`, `${result.failedIds.length === 1 ? 'One account' : `${result.failedIds.length} accounts`} could not be disconnected. Try again.`);
    else toast(single ? t('Konto getrennt', 'Account disconnected') : t(`${name} getrennt`, `${name} disconnected`));
    if (S.view === 'detail' && S.slug === slug) await loadDetail(slug);
    else await reloadList();
  } catch (error) {
    S.rowErrors[slug] = germanError(error, undefined, name);
  } finally {
    S.busy.delete(slug);
    paint();
  }
}

// ---------------------------------------------------------------- painting and events

let categoryKey = null;

/** Repaints the body; `full` also rebuilds the head (view change). The search field keeps focus. */
function paint(full = false) {
  if (!mounted()) return;
  const head = root.querySelector('.pl-top');
  const body = root.querySelector('.pl-body');
  // The head also follows the Composio state, which is only known once the list has loaded.
  const headKey = `${S.view}|${S.tab}|${S.configured}`;
  if (full || head.dataset.key !== headKey) {
    head.innerHTML = S.view === 'list' ? renderHead() : '';
    head.dataset.key = headKey;
    categoryKey = null;
  }
  if (full) {
    body.classList.remove('orbit-entry');
    void body.offsetWidth;
    body.classList.add('orbit-entry');
  }
  // The store list is patched in place; everything around it is rebuilt.
  if (!full && S.view === 'list' && S.tab === 'all' && !composioMissing() && S.catalog && body.querySelector('.pl-list')) {
    const held = firstRow(scroller(), body.querySelector('.pl-list'));
    const notices = body.querySelector('.pl-notices');
    const html = notice() + waitHint() + (S.error ? errorBand(S.error, 'retry') : '');
    if (notices._html !== html) { notices.innerHTML = html; notices._html = html; }
    chips(head, full);
    syncList(held);
    return;
  }
  const focused = full ? null : focusSelector(body);
  // A menu open on a button of the body (the access menu of an action) stays on that button through the rebuild (a sign-in
  // that finishes, a reload of the detail): the button goes back in place of its new copy; a button that is gone closes it.
  const menuAnchor = openMenuAnchor(), menuButton = menuAnchor && body.contains(menuAnchor) ? controlSelector(menuAnchor) || '' : null;
  body.innerHTML = S.view === 'list' ? renderListBody() : renderDetailBody();
  syncList();
  if (menuButton !== null) {
    const fresh = menuButton && !full ? body.querySelector(menuButton) : null;
    if (fresh && !fresh.disabled) { const placeMenu = moveMenuAnchor(fresh); requestAnimationFrame(() => placeMenu?.()); } // once more after late layout
    else closeMenuAt(menuAnchor);
  }
  chips(head, full);
  if (focused) body.querySelector(focused)?.focus({ preventScroll: true });
}

function chips(head, full) {
  const slot = head.querySelector('.pl-category-slot');
  if (slot) {
    // One row of pills: all, then the categories. "Verbunden" is a tab of the page (providers.js).
    const key = JSON.stringify(S.categories);
    if (full || categoryKey !== key) {
      categoryKey = key;
      slot.replaceChildren(filterChips({
        items: [{ value: 'Alle', label: t('Alle', 'All') }, ...S.categories.map(value => ({ value, label: categoryLabel(value) }))],
        value: S.category, label: t('Kategorie', 'Category'), onChange: setCategory, className: 'pl-categories',
      }));
    }
    slot.firstElementChild.setValue(S.category);
  }
}

/** A selector for the focused control, so a repaint can put focus back on its successor. */
function focusSelector(body) {
  const element = document.activeElement;
  if (!element || !body.contains(element)) return null;
  return controlSelector(element);
}
/** A selector that finds a control's successor after a repaint (its id or its data attribute), or null. */
function controlSelector(element) {
  if (element.id) return `#${CSS.escape(element.id)}`;
  const attribute = ['data-connect', 'data-open', 'data-action', 'data-disconnect-account', 'data-disconnect-plugin', 'data-access'].find(name => element.hasAttribute(name));
  if (!attribute) return null;
  return `[${attribute}="${CSS.escape(element.getAttribute(attribute))}"]${element.dataset.kind ? `[data-kind="${element.dataset.kind}"]` : ''}`;
}

function setCategory(value) {
  if (value === S.category) return;
  S.category = value;
  S.rowErrors = {};
  if (S.tab === 'all') paint(); else reloadList();
}

function onClick(event) {
  const target = event.target;
  if (target.closest('[data-search-clear]')) {
    const input = root.querySelector('#plSearch');
    input.value = ''; input.dispatchEvent(new Event('input', { bubbles: true })); input.focus();
    return;
  }
  const connectButton = target.closest('[data-connect]');
  if (connectButton) { connect(connectButton.dataset.connect); return; }
  const disconnectPlugin = target.closest('[data-disconnect-plugin]');
  if (disconnectPlugin) { disconnect(disconnectPlugin.dataset.disconnectPlugin, null); return; }
  const open = target.closest('[data-open]');
  if (open) { openDetail(open.dataset.open, open.dataset.kind); return; }
  const access = target.closest('[data-access]');
  if (access) { openAccessMenu(access); return; }
  const account = target.closest('[data-disconnect-account]');
  if (account && S.detail) { disconnect(S.detail.slug, [account.dataset.disconnectAccount]); return; }
  const action = target.closest('[data-action]')?.dataset.action;
  if (action === 'retry') reloadList();
  else if (action === 'back') backToList();
  else if (action === 'detail-retry') { loadDetail(); loadActions(); }
  else if (action === 'cancel-wait') { stopWaiting(); paint(); }
  else if (action === 'connect-more' && S.detail) connect(S.detail.slug, true);
  else if (action === 'disconnect' && S.detail) disconnect(S.detail.slug, null);
  else if (action === 'remove-server') removeServer();
  else if (action === 'all-actions') { S.allActions = !S.allActions; paint(); }
  else if (action === 'dismiss-error' && S.detail) { delete S.rowErrors[S.detail.slug]; paint(); }
}

function onInput(event) {
  if (event.target.id !== 'plSearch') return;
  event.target.closest('.search-field').dataset.empty = String(!event.target.value);
  clearTimeout(searchTimer);
  searchTimer = setTimeout(() => {
    const value = event.target.value.trim();
    if (value === S.q) return;
    S.q = value;
    S.rowErrors = {};
    paint(); // the whole store is here: no request per letter
  }, 80);
}

/** Letter fallback when a logo cannot load. */
function onImageError(event) {
  const image = event.target;
  if (image.tagName !== 'IMG' || !image.parentElement?.classList.contains('pl-logo')) return;
  const letter = document.createElement('b');
  letter.textContent = image.parentElement.dataset.letter || '?';
  image.replaceWith(letter);
}

/** Settings calls this when "Plugins" is chosen again: a detail page returns to the list.
 *  Returns the list's scroll position to restore, or null when nothing changed. */
export function showPluginList() {
  if (!mounted() || S.view !== 'detail') return null;
  backToList();
  return listScroll;
}

/** Mounts the store into the settings page; data reloads on every mount, list state stays. */
export function mountPluginStore(container, options = {}) {
  clearTimeout(searchTimer);
  embedded = !!options.embedded;
  root = document.createElement('div');
  root.className = 'pl';
  root.innerHTML = '<div class="pl-top"></div><div class="pl-body"></div>';
  root.addEventListener('click', onClick);
  root.addEventListener('input', onInput);
  root.addEventListener('error', onImageError, true);
  container.replaceChildren(root);
  const tab = options.connected ? 'verbunden' : 'all';
  if (tab !== S.tab) Object.assign(S, { tab, rowErrors: {} });
  if (options.connected) S.q = '';
  Object.assign(S, { view: 'list', slug: null, kind: null, detail: null, notice: '', configured: tab === 'all' ? S.catalogConfigured : null, list: [], loaded: false, error: '' });
  paint(true);
  reloadList();
  return { refresh(configured) {
    if (!container.contains(root) || !mounted()) return;
    clearTimeout(searchTimer);
    if (!configured) stopWaiting();
    Object.assign(S, { configured, q: '', category: 'Alle', list: [], loaded: false, catalog: null, catalogConfigured: null, rowErrors: {}, notice: '' });
    reloadList();
  } };
}
