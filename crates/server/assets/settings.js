// Settings (Figma 05 "Einstellungen"): a full-window screen with its own navigation card and
// the pages Profil, Allgemein, Darstellung, Personalisierung, Programme, Plugins, Nutzung, Arbeitsumgebung,
// Sicherheit and Tresor. Programme and Plugins (every connection, ADR 15) are providers.js. Everything is read
// from and saved to the server API.
import { macMoveRows } from './core/mac-moves.js';
import { api, applyAppSettings, bindResize, can, CHROME_URL, hasNative, copyButton, macBrowser, nativeInvoke, onServerEvent, onThisMac, paysSelf, saveSettings, store, toast, readCurrent } from './core/app.js';
import { dropdownHtml, esc, avatar, AVATAR_COLORS, AVATAR_FONTS, closePops, confirmDialog, curve, copyText, field, fieldLine, glideHeight, modal, ms, reducedMotion, germanError, plainServerLine, loadingRing, loadingText, ringWhile, searchField, trapFocus, setBusy, VAULT_UNREADABLE, watchRows } from './core/ui.js';
import { switchHtml, switchSaves } from './core/cell-switch.js';
import { hydrateNumberStepper, numberStepperHtml } from './core/number-stepper.js';
import { formatNumber } from './core/number-value.js';
import { brandLogo, svg } from './core/icons.js';
import { lang, languageChoice, languageReloading, t } from './core/i18n.js';
import { waitsForUser } from './core/mission-notice.js';
import { COUNTRIES, SECRET_FIELDS, SECRET_PLACEHOLDERS, VAULT_KIND_FIELDS, VAULT_REQUIRED, cardExpired, countryCode, secretLabel, vaultFieldError, vaultSummary } from './core/secret-fields.js';
import { logoHtml as brandLogoHtml } from './core/brand-logos.js';
import { liven, mountAll } from './core/orbi.js';
import { HARNESS_ORDER, harnessName, modelName, APPROVAL_MODES, approvalMode } from './core/models.js';
import { appUpdates, isLooking, lookForUpdate, onAppUpdates, openUpdate, updateLabel } from './core/app-update.js';
import { openWhatsNew, RELEASE, releaseDate } from './core/whats-new.js';
import { dictationChoice, known as dictationShape, macDictation, refreshMacDictation } from './core/dictation.js';
import { appleOffWords, dictationAction, endTrial, hasModels, modelsBusy, modelsHtml, showProgress } from './dictation-page.js';
import { mountProviders, providersMounted, showProvidersTab } from './providers.js';
import { memoryEntries, orbOf, tintOf } from './orbis.js';
import { frontMatterAsCode, markdownHtml } from './core/markdown.js';
import { errorBand, showPluginList } from './plugins.js';
import { openSkillEditor, skillTitle } from './skills.js';
import { grantLines, listPurchaseGrants, revokeGrant } from './routines.js';

// The order of 0.3.0 (maintainer, 2026-12-15): fixed groups, nothing folds away.
const PAGES = [
  ['OrbitBot', [
    ['general', t('Allgemein', 'General'), 'gear'],
    ['knowledge', t('Wissen', 'Knowledge'), 'book'],
    ['skills', 'Skills', 'list'],
  ]],
  [t('Verbindungen und Nutzung', 'Connections and usage'), [
    ['programs', t('Programme', 'Programs'), 'cpu'],
    ['providers', 'Plugins', 'store'],
    ['usage', t('Nutzung', 'Usage'), 'gauge'],
  ]],
  [t('System und Zugriff', 'System and access'), [
    ['workspace', hasNative() ? 'Mac' : t('Diktieren', 'Dictation'), hasNative() ? 'desktop' : 'mic'],
    ...(hasNative() ? [['dictation', t('Diktieren', 'Dictation'), 'mic']] : []), // the speech models of this Mac (dictation-page.js)
    ['security', t('Freigaben', 'Approvals'), 'shield'],
    ['vault', t('Tresor', 'Vault'), 'lock'],
  ]],
];
const TITLES = { profile: t('Profil', 'Profile'), ...Object.fromEntries(PAGES.flatMap(([, pages]) => pages.map(([id, title]) => [id, title]))) };
/** The name of a page. In a browser "Diktieren" is "Mac" where there is no dictation. */
const pageName = page => (page === 'workspace' && !can('speech') ? 'Mac' : TITLES[page]);
const pageIcon = (page, icon) => (page === 'workspace' && !can('speech') ? 'desktop' : icon);
const HARNESS_COLOR = { claude: '--anbieter-claude-code', codex: '--anbieter-codex', cursor: '--anbieter-cursor', antigravity: '--anbieter-antigravity' };
const REASONS = { geld: t('Geld ausgeben', 'Spend money'), veroeffentlichen: t('Etwas veröffentlichen', 'Publish something'), nachricht: t('In deinem Namen schreiben', 'Write in your name'), loeschen: t('Etwas endgültig löschen', 'Delete something for good'), geheimnis: t('Ein Passwort aus dem Tresor nutzen', 'Use a password from the vault'), system: t('Konto oder System ändern', 'Change an account or the system'), dauerhaft: t('Etwas dauerhaft ändern', 'Change something permanently'), kalender: t('Deinen Kalender lesen', 'Read your calendar'), privat: t('Private Daten auf dem Mac lesen', 'Read private data on your Mac') };
const INSTRUCTIONS_MAX = 8000;
const RESET_TEXT = t('Alle Einstellungen gehen auf den Anfang zurück. Orbis und Chats bleiben.', 'All settings go back to how they were at the start. Orbis and chats stay.');
const DEFAULT_ACCENT = '#f5f5f5';
const locale = lang === 'en' ? 'en-GB' : 'de-DE';
const number = value => formatNumber(value || 0, { locale });
const money = value => formatNumber(value, { locale, style: 'currency', currency: 'USD' });
const date = value => new Date(value).toLocaleString(locale, { day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit' });
const bots = () => store.get().bots || [];
const botName = id => bots().find(bot => bot.id === id)?.name || 'Orbi';
/** The server as the user knows it. In the Mac app the address of this page is only its tunnel (127.0.0.1); an older app does
 *  not name the server. */
const host = () => {
  if (!hasNative()) return location.host || t('Dieser Server', 'This server');
  const server = cache.native.server;
  return server?.onThisMac ? t('Auf diesem Mac', 'On this Mac') : server?.address || t('Dein Server', 'Your server');
};
const tasks = count => t(`${number(count)} ${count === 1 ? 'Aufgabe' : 'Aufgaben'}`, `${number(count)} ${count === 1 ? 'task' : 'tasks'}`);

/** api() for changes. A failure is shown inline by the caller (page band, form error), never as a pill. */
const ask = (path, method = 'GET', body) => api(path, method, body, true);

/** Approval and rule texts may name a plugin tool ("mcp__composio__GMAIL_SEND_EMAIL"); show the app instead. */
function toolApp(text) {
  const match = String(text || '').match(/mcp__([a-z0-9_-]+?)__([a-z0-9_]+)/i);
  if (!match) return null;
  const app = match[1].toLowerCase() === 'composio' ? match[2].split('_')[0] : match[1];
  return app.charAt(0).toUpperCase() + app.slice(1).toLowerCase();
}

// ---------------------------------------------------------------- building blocks (Figma 05)

const section = (title, body, anchor = '') => `<section class="st-section"${anchor ? ` data-anchor="${anchor}"` : ''}>${title ? `<h2>${esc(title)}</h2>` : ''}${body}</section>`;
const card = (body, extra = '') => `<div class="card"${extra}>${body}</div>`;
/** `text` is one line or a list of lines (each its own line under the title). */
const listRow = ({ title, text = '', end = '', icon = '', cls = '', lead = '', under = '' }) => `<div class="st-row ${cls}">${lead || (icon ? svg(icon, 16) : '')}<span class="st-text"><b>${esc(title)}</b>${[text].flat().filter(Boolean).map(line => `<small>${esc(line)}</small>`).join('')}${under}</span>${end ? `<span class="st-end">${end}</span>` : ''}</div>`;
const switches = switchSaves(); // what is on its way to the server shows over what is saved
const toggleSwitch = (key, checked, label, disabled = false) => switchHtml({ selected: !!(switches.wanted(key) ?? checked), disabled, ariaLabel: label, inputAttrs: { 'data-toggle': key }, className: 'st-switch' });
/** A setting with a few fixed values: a list button at the end of the row. `name` is what a screen reader says for it (the row's title). */
const choice = (setting, choices, current, name) => dropdownHtml({ id: `setting-${setting}`, className: 'st-choice', options: choices, value: switches.wanted(`setting.${setting}`) ?? current, label: name });
/** `attributes` with aria-busy="true": a ring turns in front of the words ("Wird installiert …"). */
const button = (text, attributes = '', kind = '') => `<button type="button" class="btn ${kind}" ${attributes}>${attributes.includes('aria-busy="true"') ? loadingRing(14) : ''}${esc(text)}</button>`;
const value = (text, small = false) => `<span class="st-value${small ? ' small' : ''}">${esc(text)}</span>`;

/** The server's CSP blocks style="" in markup; sizes and colours go through the CSSOM instead. */
const applyCss = element => element.querySelectorAll('[data-css]').forEach(item => { item.style.cssText = item.dataset.css; });


// ---------------------------------------------------------------- state

let root;
let content;
let currentPage = 'general';
let currentSettings = store.get().appSettings || null;
let previousFocus = null;
let pendingAnchor = null;
let usageRange = 'week';
let sharesAt = null; // when the bars of "Pro Orbi" first showed on this visit: they grow once, a repaint goes on where they are
let loadSequence = 0;
let speechBusy = false;
let pageError = '';   // shown as a red band under the title when an action on the page fails
let loadError = null; // { page, message } when the data of a page could not be loaded
let instructionsError = ''; // the profile page still works without the shared instructions
const scrollPositions = new Map();
let drawnPage = '', placedAt = 0, errorShown = ''; // the page that stands in the content, where it was put, and the failure it names
const SAVED_ON_LEAVE = ['[data-input-setting="name"]', '[data-input-setting="occupation"]']; // saved when the field is left, without a button
const DRAFT_FIELDS = ['[data-instructions]', '#settingsRuleContains', ...SAVED_ON_LEAVE];
let painting = false;
const savingFields = new Map(); // field selector → the text on its way to the server
let savingInstructions = null, instructionsElsewhere = false; // the text on its way; another window saved one while a draft stands here
const drafts = new Map(); // typed but unsaved text of the open page: field selector → text
let usageSequence = 0;
const cache = { dictation: null, limits: null, checkin: null, instructions: null, skills: null, usage: null, rules: null, grants: null, secrets: null, permissions: null, native: {} };

function applyServerSettings(value) {
  currentSettings = value;
  applyAppSettings(value);
}

let savingOwn = 0; // changes on their way from this page: whoever saves them draws the answer
async function saveOwn(patch) {
  savingOwn++;
  try { return await saveSettings(patch, true); } finally { savingOwn--; }
}

/** The settings changed, here or in another window: the open page shows the new values. While someone types in it or has a
 *  list open only the profile line follows, so nothing is taken away under their hands. */
function adoptSettings(value) {
  const same = JSON.stringify(value) === JSON.stringify(currentSettings);
  currentSettings = value;
  if (same || languageReloading() || !root?.classList.contains('open')) return;
  if (savingOwn || inUse()) paintProfile(); else render();
}
/** A list is open, a field is being typed in or a pressed button waits for the server: a repaint would take it away. */
function inUse() {
  const active = document.activeElement;
  // An open list hangs on the page's body, not in the content.
  return !!document.querySelector('.popover:not([data-exiting])') || !!content.querySelector('.btn.busy') || (content.contains(active) && active.matches('textarea, [contenteditable="true"], input:not([type="checkbox"], [type="radio"], [type="range"], [type="button"])'));
}

async function updateSettings(patch, message = t('Gespeichert', 'Saved')) {
  const saved = await saveOwn(patch); // a failure shows as the band under the page title
  currentSettings = saved;
  if (languageReloading()) return saved; // the page reloads in the new language: no repaint, no toast in the old one
  if (root?.classList.contains('open')) render();
  if (message) toast(message);
  return saved;
}

// ---------------------------------------------------------------- window

function build() {
  if (root) return;
  root = document.createElement('div');
  root.id = 'settingsWindow';
  root.className = 'st-window';
  root.setAttribute('role', 'dialog');
  root.setAttribute('aria-modal', 'true');
  root.setAttribute('aria-label', t('Einstellungen', 'Settings'));
  root.tabIndex = -1;
  root.setAttribute('aria-hidden', 'true');
  root.innerHTML = `<div class="st-card"><nav class="st-nav" aria-label="${t('Einstellungen', 'Settings')}">
      <div class="st-nav-gap"></div>
      <button type="button" class="st-back" data-close-settings title="${t('Zurück zum Chat', 'Back to chat')}">${svg('chevl', 16)}<span>${t('Zurück zum Chat', 'Back to chat')}</span></button>
      <div class="st-nav-gap small"></div>
      <button type="button" class="st-profile" data-page="profile" title="${t('Profil', 'Profile')}"><span id="settingsAvatar">${avatar('', true)}</span><span class="st-profile-text"><b id="settingsProfileName">${t('Dein Name', 'Your name')}</b><small>${t('Profil', 'Profile')}</small></span>${svg('chevr', 16)}</button>
      ${PAGES.map(([group, pages]) => `<div class="st-nav-group" role="group" aria-label="${esc(group)}"><div class="group-title">${esc(group)}</div>${pages.map(([id, , icon]) => `<button type="button" data-page="${id}" title="${esc(pageName(id))}">${svg(pageIcon(id, icon), 16)}<span>${esc(pageName(id))}</span></button>`).join('')}</div>`).join('')}
    </nav></div>
    <hr class="resize-handle st-resize" data-resize="sidebar" data-settings="1" aria-label="${t('Breite der Navigation', 'Width of the navigation')}" aria-orientation="vertical" tabindex="0" title="${t('Ziehen · Doppelklick für Standard', 'Drag · double-click for default')}">
    <div class="st-scroll"><main class="st-content" id="settingsContent"></main></div>`;
  document.body.append(root);
  bindResize(root.querySelector('.st-resize'), 'links');
  content = root.querySelector('#settingsContent');
  root.addEventListener('click', event => {
    if (!event.target.closest('[data-close-settings]')) return;
    event.preventDefault();
    closeSettings();
  });
  root.addEventListener('keydown', event => { if (event.key === 'Tab') trapFocus(event, root); });
  // Escape closes settings even when focus is on the page body; dialogs and menus close first.
  window.addEventListener('keydown', event => {
    if (event.key !== 'Escape' || !root.classList.contains('open') || document.querySelector('.modal.open, .pop.open, .popover:not([data-exiting]), .command__backdrop')) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    // In a text field Escape leaves only that field: an inline form with "Abbrechen" closes, any
    // other field loses focus. The next Escape closes the settings.
    const field = event.target.closest?.('input:not([type="checkbox"], [type="radio"], [type="range"], [type="button"]), textarea, [contenteditable="true"]');
    if (field && root.contains(field)) {
      const cancel = field.closest('form')?.querySelector('[data-key-cancel], [data-escape-cancel]');
      if (cancel) { cancel.click(); root.focus({ preventScroll: true }); }
      else field.blur();
      return;
    }
    // In an unfolded part of the approvals Escape folds only that part.
    const part = currentPage === 'security' && content.contains(event.target)
      && (event.target.closest('[data-anchor]')?.querySelector('[data-action="sec-toggle"][aria-expanded="true"]')
        || (event.target.closest('[data-anchor="orbis"]') && content.querySelector('#sec-add[aria-expanded="true"]')));
    if (part) { toggleSection(part.dataset.section); return; }
    closeSettings();
  }, true);
  root.querySelector('.st-nav').addEventListener('click', event => {
    const button = event.target.closest('[data-page]');
    if (button) openSettings(button.dataset.page);
  });
  content.addEventListener('click', guarded(onClick));
  content.addEventListener('keydown', event => {
    const tile = event.target.closest('.st-mode');
    if (!tile || event.altKey || event.metaKey || event.ctrlKey) return;
    const tiles = [...tile.parentElement.children], at = tiles.indexOf(tile), last = tiles.length - 1;
    const next = { ArrowLeft: at - 1, ArrowUp: at - 1, ArrowRight: at + 1, ArrowDown: at + 1, Home: 0, End: last }[event.key];
    if (next === undefined) return;
    event.preventDefault(); // also keeps core/ui.js from choosing the one that is reached
    tiles[(next + tiles.length) % tiles.length].focus();
  });
  // The tile with the focus is the one Tab leaves from; from outside, Tab reaches the chosen one.
  for (const type of ['focusin', 'focusout']) content.addEventListener(type, event => {
    const tile = event.target.closest('.st-mode');
    if (tile) for (const each of tile.parentElement.children) each.tabIndex = (type === 'focusin' ? each === tile : each.getAttribute('aria-checked') === 'true') ? 0 : -1;
  });
  const changed = guarded(event => saveField(event.target), true), left = guarded(event => saveField(event.target, true), true);
  content.addEventListener('change', event => { if (!painting) changed(event); }); // Chromium also reports a change when a field is taken out of the page
  // A field that was drawn anew while something was typed into it holds that text without the browser calling it a change.
  // Not when only the program is changed (the field keeps the focus there). And only then: a guarded handler clears the reason of the last failure, and the focus moves all the time.
  content.addEventListener('focusout', event => { if (!painting && document.hasFocus() && SAVED_ON_LEAVE.some(field => drafts.has(field) && event.target.matches(field))) left(event); });
  content.addEventListener('submit', guarded(onSubmit));
  content.addEventListener('input', onInput);
  content.addEventListener('keydown', event => {
    if (event.key === 'Enter' && event.target.matches('[data-input-setting]')) event.target.blur();
  });
}

/** Event handlers never leak a rejected promise: a failed action shows its reason under the page title. */
function guarded(handler, saves = false) {
  return async event => {
    const sequence = loadSequence;
    pageError = errorShown = '';
    try { await handler(event); }
    catch (error) {
      // On another page by now, or closed: the band there would not say what failed, so a toast does.
      if (sequence !== loadSequence || !root?.classList.contains('open')) { if (!languageReloading()) toast(`${saves ? t('Nicht gespeichert. ', 'Not saved. ') : ''}${germanError(error)}`, true); return; }
      pageError = germanError(error);
      render();
    }
  };
}

export async function openSettings(page = 'general', anchor = null) {
  closePops();
  build();
  if (page === 'plugins') { page = 'providers'; anchor = 'plugins'; } // the old page id (links, search)
  if (page === 'appearance') { page = 'general'; anchor ||= 'look'; } // now part of Allgemein
  if (page === 'personalization') page = anchor === 'brain' ? 'knowledge' : 'profile';
  if (page === 'programs' && anchor === 'composio') page = 'providers';
  if (page === 'providers' && anchor === 'programs') { page = 'programs'; anchor = null; } // programs were a tab of Anbieter
  if (page === 'workspace' && anchor === 'speech' && TITLES.dictation) page = 'dictation'; // in the Mac app a page of its own
  if (!TITLES[page]) page = 'general';
  const whatOpen = root.classList.contains('open');
  if (!whatOpen) previousFocus = document.activeElement;
  if (whatOpen) scrollPositions.set(currentPage, scroller().scrollTop);
  if (page === 'providers' && whatOpen && currentPage === 'providers' && !anchor) showPluginList(); // chosen again: a plugin's detail returns to its list
  const changed = whatOpen && page !== currentPage;
  if ((page === 'providers' || page === 'programs') && (!whatOpen || currentPage !== page)) content.replaceChildren(); // fresh state on every visit
  if (page !== currentPage || !whatOpen) pageError = '';
  loadError = null;
  if (page !== 'dictation') endTrial();
  currentPage = page;
  pendingAnchor = anchor;
  drawnPage = ''; // opened anew: where this page was scrolled to before must not cancel the place asked for now
  void root.offsetWidth; // the first open has just built the window: without this it would appear without its fade
  root.classList.add('open');
  root.dataset.page = page;
  syncPermissionPolling();
  document.body.classList.add('st-opened');
  root.setAttribute('aria-hidden', 'false');
  root.querySelectorAll('.st-nav [data-page]').forEach(button => {
    if (button.dataset.page === page) {
      button.setAttribute('aria-current', 'page');
      button.scrollIntoView({ block: 'nearest' });
    }
    else button.removeAttribute('aria-current');
  });
  if (changed || !whatOpen) sharesAt = null;
  render();
  if (changed) { content.classList.remove('orbit-entry'); void content.offsetWidth; content.classList.add('orbit-entry'); } // tab switch: the new page fades in
  const sequence = ++loadSequence;
  try {
    if (!currentSettings) {
      const settings = await api('settings', 'GET', undefined, true);
      if (sequence !== loadSequence) return;
      if (!currentSettings) applyServerSettings(settings);
    }
    if (sequence === loadSequence && currentPage === page) {
      render();
      await loadPage(page, sequence);
    }
  } catch (error) {
    // A page that cannot load must not stay on "… wird geladen" forever: say why and offer a retry.
    if (sequence === loadSequence && currentPage === page) { loadError = { page, message: germanError(error, t('Die Seite konnte nicht geladen werden.', 'The page could not be loaded.')) }; render(); }
  }
  requestAnimationFrame(() => {
    if (sequence !== loadSequence) return;
    const at = document.activeElement, above = at?.closest('[role="dialog"], [role="alertdialog"]') && !at.closest('[data-exiting]'); // the search opened while the page loaded keeps its field
    if (!whatOpen && !root.contains(at) && !above) root.focus({ preventScroll: true }); // the dialog itself, unless a field was chosen while the page loaded: no focus ring on the first row; Tab goes on from here
    keepScroll();
    restoreScroll();
    pendingAnchor = null;
  });
}

window.addEventListener('orbit:close-settings', () => closeSettings()); // a chat was chosen in the search or by its number
export function closeSettings() {
  if (!root?.classList.contains('open')) return;
  scrollPositions.set(currentPage, scroller().scrollTop);
  root.classList.remove('open');
  endTrial();
  readCurrent(); // what arrived behind the settings is seen now
  syncPermissionPolling();
  document.body.classList.remove('st-opened');
  root.setAttribute('aria-hidden', 'true');
  loadSequence++;
  previousFocus?.focus?.({ preventScroll: true, focusVisible: false });
}

const scroller = () => root.querySelector('.st-scroll');

/** Before a repaint: where the person scrolled to since the last one is where the page stays, whatever it was opened for. */
function keepScroll() {
  if (drawnPage !== currentPage || !root?.classList.contains('open')) return;
  const at = scroller().scrollTop;
  if (Math.abs(at - placedAt) > 1) { scrollPositions.set(currentPage, at); pendingAnchor = null; }
}

/** The page drawn anew goes back to where it was. A place asked for (a search hit) holds until the page has loaded: it may only
 *  come with the data, and it is reached at once, because the next repaint would stop a glide. */
function restoreScroll() {
  if (!root?.classList.contains('open')) return;
  const target = pendingAnchor && content.querySelector(`[data-anchor="${pendingAnchor.replace(/[^a-z0-9-]/gi, '')}"]`);
  if (target) {
    target.scrollIntoView({ block: 'start' });
    scrollPositions.set(currentPage, scroller().scrollTop);
  } else scroller().scrollTop = scrollPositions.get(currentPage) || 0;
  placedAt = scroller().scrollTop;
}

function paintProfile() {
  const name = (currentSettings?.name || store.get().serverState?.me?.name || '').trim();
  root.querySelector('#settingsProfileName').textContent = name || t('Dein Name', 'Your name');
  root.querySelector('#settingsAvatar').innerHTML = avatar(name || '?', true, currentSettings || {});
}

/** The head of a page: its name, one sentence where the name does not say it all, and at the right THE button of the page. */
function pageTitle(page, failed = false) {
  const [lead, action] = failed ? [] : page === 'skills' && cache.skills
    ? [t('So erledigen alle Orbis wiederkehrende Aufgaben.', 'How your Orbis handle recurring tasks.'),
      cache.skills.length ? `<button type="button" class="btn primary" data-action="skill-add">${svg('plus', 16)}${t('Skill hinzufügen', 'Add skill')}</button>` : '']
    : page === 'vault' && cache.secrets
      ? [paysSelf() ? t('Passwörter, Schlüssel, Notizen und Lieferadressen, die deine Orbis benutzen dürfen. Geheimes wird nie angezeigt.', 'Passwords, keys, notes and delivery addresses your Orbis may use. Secrets are never shown.')
        : t('Passwörter, Schlüssel, Karten, Notizen und Lieferadressen, die deine Orbis benutzen dürfen. Geheimes wird nie angezeigt.', 'Passwords, keys, cards, notes and delivery addresses your Orbis may use. Secrets are never shown.'),
        `<button type="button" class="btn primary" data-action="open-vault">${svg('plus', 16)}${t('Neuer Eintrag', 'New entry')}</button>`]
      : [];
  return `<header class="st-title"><div><h1>${esc(pageName(page))}</h1>${lead ? `<p>${lead}</p>` : ''}</div>${action || ''}</header>`;
}

function render() {
  if (!content) return;
  keepScroll();
  const failed = pageError && pageError !== errorShown;
  if (failed) { scrollPositions.set(currentPage, 0); pendingAnchor = null; } // the reason stands at the top
  errorShown = pageError;
  drawnPage = '';
  paintProfile();
  if (loadError?.page === currentPage) {
    content.innerHTML = `${pageTitle(currentPage, true)}${errorBand(loadError.message, 'reload-page')}`;
    return;
  }
  if (!currentSettings) {
    content.innerHTML = `<p class="st-load" role="status">${loadingRing()}${t('Einstellungen werden geladen …', 'Loading settings …')}</p>`;
    return;
  }
  if (currentPage === 'providers' || currentPage === 'programs') {
    // Programme and Plugins render and load themselves; they stay mounted across settings repaints. Plugins' anchors are its tabs.
    const mode = currentPage === 'programs' ? 'programs' : 'plugins';
    if (!providersMounted(content, mode)) mountProviders(content, mode === 'programs' ? 'programs' : pendingAnchor || 'plugins');
    else if (pendingAnchor && mode === 'plugins') showProvidersTab(pendingAnchor);
    if (mode === 'plugins') pendingAnchor = null;
    restoreScroll();
    drawnPage = currentPage;
    return;
  }
  const renderers = { profile: renderProfile, general: renderGeneral, knowledge: renderKnowledge, skills: renderSkills, usage: renderUsage, workspace: renderWorkspace, dictation: () => dictationSection(store.get().serverState || {}), security: renderSecurity, vault: renderVault };
  const keep = keepFocus();
  painting = true; // the old field loses the focus here: that is no leaving
  runStepper?.destroy(); // ends a held button before its stepper goes
  runStepper = null;
  try { content.innerHTML = `${pageTitle(currentPage)}${pageError ? errorBand(pageError) : ''}${renderers[currentPage]()}`; } finally { painting = false; }
  applyCss(content);
  if (['workspace', 'dictation'].includes(currentPage)) drawnDictation = dictationShape(cache.dictation);
  if (currentPage === 'dictation') showProgress(content, cache.dictation);
  mountAll(content);
  hydrateRuns();
  for (const [selector, text] of [...drafts]) {
    const draftField = content.querySelector(selector);
    if (!draftField || draftField.disabled) continue;
    draftField.value = text;
    draftField.dispatchEvent(new Event('input', { bubbles: true })); // counter and buttons follow
  }
  keep();
  restoreScroll();
  drawnPage = currentPage;
  // WebKit (the Mac app) scrolls to the caret of a field that got its focus back, but only with the next frame: the reason wins.
  if (failed) requestAnimationFrame(() => requestAnimationFrame(() => { if (errorShown && drawnPage === currentPage) scroller().scrollTop = 0; }));
}

/** A repaint keeps focus on the same control (switches, pills, buttons with data keys). */
function keepFocus() {
  const active = document.activeElement;
  const element = active?.matches('.select__trigger') ? active.closest('.cell-select') : active; // a select keeps focus by its id
  if (!element || !content.contains(element)) return () => {};
  const attribute = ['id', 'data-toggle', 'data-action', 'data-program', 'data-instructions', 'data-input-setting', 'data-rule-delete', 'data-except', 'data-mode', 'data-except-app', 'data-revoke-grant', 'data-vault-edit', 'data-vault-delete', 'data-skill', 'data-permission'].find(name => element.hasAttribute(name));
  const selector = element.matches('[data-setting]') ? `[data-setting="${element.dataset.setting}"][data-value="${element.dataset.value}"]`
    : attribute ? `[${attribute}="${CSS.escape(element.getAttribute(attribute))}"]` : null;
  const { selectionStart, selectionEnd } = element;
  // A model's button changes with its state: "Download" becomes "Cancel". Never on to "Delete" or "Turn off", which a second
  // Enter would press: then the row itself has the focus.
  const model = element.closest('[data-model-row]')?.dataset.modelRow;
  return () => {
    let next = selector && content.querySelector(selector);
    if (!next && element.id.startsWith('approval-')) next = content.querySelector('#sec-add'); // back to the standard: the Orbi's row is gone
    if (!next && model) {
      const row = content.querySelector(`[data-model-row="${CSS.escape(model)}"]`);
      next = row?.querySelector(':is([data-action="dictation-load"], [data-action="dictation-cancel"]):not(:disabled)') || row;
      if (next === row && row) row.tabIndex = -1;
    }
    next?.focus({ preventScroll: true });
    if (next && selectionStart != null) next.setSelectionRange?.(selectionStart, selectionEnd);
  };
}

/** `quiet`: read again behind an open page. It repaints only when something changed: a repaint could take a button away under a press. */
async function loadPage(page, sequence = loadSequence, quiet = false) {
  const shown = quiet && JSON.stringify(cache);
  const valid = () => sequence === loadSequence && currentPage === page;
  // A late response must not replace a newer page's data on its next repaint.
  const read = async (key, path) => {
    const before = cache[key];
    const value = await api(path, 'GET', undefined, true);
    if (valid() && cache[key] === before) cache[key] = key === 'instructions' ? value.text : value;
  };
  if (page === 'general') {
    if (!quiet) loadRuns(valid);
    await Promise.all([read('checkin', 'checkin'), read('mac', 'mac').catch(() => {}), read('macMoves', 'mac-moves').catch(() => {}), loadNative(valid)]);
  } else if (page === 'profile') {
    // Name, job and picture need no server read: a failure only affects "Gemeinsame Anweisungen".
    try { await read('instructions', 'instructions'); instructionsError = ''; }
    catch (error) { if (valid()) instructionsError = germanError(error, t('Die gemeinsamen Anweisungen konnten nicht geladen werden.', 'The shared instructions could not be loaded.')); }
  }
  else if (page === 'knowledge') await loadSummary();
  else if (page === 'skills') await read('skills', 'skills');
  else if (page === 'usage') await loadUsage();
  else if (page === 'workspace' || page === 'dictation') { await loadDictation(); return; } // syncPermissionPolling already started the permission read
  else if (page === 'security') {
    const before = cache.grants;
    const [, grants] = await Promise.all([read('rules', 'approval-rules'), listPurchaseGrants().catch(() => null)]);
    // A failed reload keeps a list that was already shown; only a first failure shows the error band.
    if (valid() && cache.grants === before && (grants || !before)) cache.grants = grants;
  }
  else if (page === 'vault') {
    const before = cache.secrets, secrets = await readVault(); // the entries and the facts their rows show
    if (valid() && cache.secrets === before) cache.secrets = secrets;
  }
  if (valid() && !(quiet && JSON.stringify(cache) === shown)) render();
}

async function loadNative(valid) {
  if (!hasNative()) return;
  try {
    const [status, paused] = await Promise.all([
      nativeInvoke('app_status'),
      nativeInvoke('mac_access_paused').catch(() => null), // a Mac app before this switch
    ]);
    if (!valid()) return;
    const stopped = typeof paused === 'object' ? paused?.paused : paused;
    cache.native = { openAtLogin: !!status?.openAtLogin, backgroundWork: !!status?.backgroundWork, bridgeError: status?.bridgeError || '', server: status?.server, autoUpdates: status?.updates?.auto, macAccess: typeof stopped === 'boolean' ? !stopped : undefined };
  } catch {}
}

const listOpen = () => !!document.querySelector('.popover:not([data-exiting])');
const onDictationPage = () => root?.classList.contains('open') && ['workspace', 'dictation'].includes(currentPage);
/** A model loads, or macOS asks about Apple's recognition (`state` alone says "ready" then, if a model is in use). */
const dictationBusy = state => modelsBusy(state) || state?.state === 'installing' || state?.apple?.state === 'installing';
/** Dictation on this Mac: its state, asked again while it installs. */
let dictationTimer = 0;
let drawnDictation; // the state the page shows: while a download runs, only its numbers may differ without a repaint
async function loadDictation() {
  clearTimeout(dictationTimer);
  const state = await refreshMacDictation();
  cache.dictation = state;
  clearTimeout(dictationTimer);
  const busy = dictationBusy(state);
  // Closed or on another page: still followed to the end, so the chat learns that it can dictate now.
  if (!onDictationPage()) { if (busy) dictationTimer = setTimeout(loadDictation, 5000); return; }
  if (busy && dictationShape(state) === drawnDictation) showProgress(content, state);
  else if (listOpen()) { dictationTimer = setTimeout(loadDictation, 1000); return; } // not under an open list
  else render();
  if (busy) dictationTimer = setTimeout(loadDictation, modelsBusy(state) ? 1000 : 3000);
}

// The last known Mac permissions survive a restart: the page shows them at once and only changes when a fresh read differs.
// Until this window's first read only an "allowed" from before counts: an old "not allowed" may be stale.
const PERMISSION_KEY = 'orbit.mac-permissions';
try { cache.permissions = JSON.parse(localStorage.getItem(PERMISSION_KEY) || 'null'); } catch {}
let permissionRead, permissionTimer, silenceTimer, permissionsFresh = false;
const showingPermissions = () => hasNative() && !document.hidden && ['workspace', 'general'].includes(currentPage) && root?.classList.contains('open');
function loadPermissions() {
  if (!showingPermissions()) return;
  permissionRead ||= nativeInvoke('permission_status').then(permissions => {
    if (!permissions) return;
    const changed = !permissionsFresh || JSON.stringify(cache.permissions) !== JSON.stringify(permissions);
    permissionsFresh = true;
    if (!changed) return;
    cache.permissions = permissions;
    try { localStorage.setItem(PERMISSION_KEY, JSON.stringify(permissions)); } catch {}
    if (showingPermissions()) render();
  }).catch(() => {}).finally(() => {
    permissionRead = null;
    // "Allow" in macOS's own prompt moves no focus: while General says that nothing comes through, it asks again.
    clearTimeout(silenceTimer);
    if (currentPage === 'general' && silenced()) silenceTimer = setTimeout(loadPermissions, 4000);
  });
  return permissionRead;
}
/** Notifications are on here, but macOS lets nothing through: never asked (null) or refused (false). An older Mac app does not say. */
function silenced() {
  const n = currentSettings?.notifications || {};
  return hasNative() && permissionsFresh && [null, false].includes(cache.permissions?.notifications) && !!n.enabled && !!((n.direct && n.group && n.routine) || n.approval);
}

function syncPermissionPolling() {
  clearInterval(permissionTimer);
  if (!showingPermissions()) return;
  loadPermissions();
  if (currentPage === 'workspace') permissionTimer = setInterval(loadPermissions, 4000);
}
if (hasNative()) {
  document.addEventListener('visibilitychange', syncPermissionPolling);
  window.addEventListener('focus', loadPermissions);
}

// Keep the open settings page, its unfolded parts and the scroll position when translations are reloaded.
const LANGUAGE_RETURN = 'orbit.settings.language-return';
// A plain reload keeps them too: the address only names the chat, so the page is kept per tab.
const keepOnReload = (event) => {
  // A page kept in the back-forward cache comes back as it was; only a real unload saves the page.
  if (event?.persisted || !root?.classList.contains('open')) return;
  try { sessionStorage.setItem(LANGUAGE_RETURN, JSON.stringify({ page: currentPage, scroll: scroller().scrollTop, open: [...openSections], drafts: [...drafts].filter(([field]) => !SAVED_ON_LEAVE.includes(field)), at: Date.now() })); } catch {}
};
window.addEventListener('orbit:language-reload', keepOnReload);
window.addEventListener('pagehide', keepOnReload);
queueMicrotask(() => {
  let restore;
  try { restore = JSON.parse(sessionStorage.getItem(LANGUAGE_RETURN) || 'null'); sessionStorage.removeItem(LANGUAGE_RETURN); } catch {}
  if (!restore || !TITLES[restore.page] || !(Date.now() - restore.at < 30000)) return; // only right after a reload, not a later visit in this tab
  scrollPositions.set(restore.page, restore.scroll);
  for (const name of restore.open || []) openSections.add(name);
  for (const [field, text] of restore.drafts || []) if (DRAFT_FIELDS.includes(field)) drafts.set(field, text);
  build();
  root.dataset.restoringLanguage = '';
  openSettings(restore.page);
  requestAnimationFrame(() => { delete root.dataset.restoringLanguage; });
});

// ---------------------------------------------------------------- pages

/** Figma 05.01. OrbitBot has no account: the profile is the name, the look of the avatar and the server. */
const nameFields = () => listRow({ title: 'Name', text: t('So sprechen dich deine Orbis an.', 'How your Orbis address you.'), end: `<input class="field small" data-input-setting="name" maxlength="100" value="${esc(currentSettings.name)}" placeholder="${t('Dein Name', 'Your name')}" aria-label="Name">` })
  + listRow({ title: t('Beruf', 'Occupation'), text: t('Hilft deinen Orbis, passende Beispiele zu finden.', 'Helps your Orbis find fitting examples.'), end: `<input class="field small" data-input-setting="occupation" maxlength="120" value="${esc(currentSettings.occupation)}" placeholder="${t('z. B. Studentin', 'e.g. student')}" aria-label="${t('Beruf', 'Occupation')}">` });

function renderProfile() {
  const name = (currentSettings.name || '').trim();
  const colors = AVATAR_COLORS.map(([id, label]) => `<button type="button" class="st-color" data-setting="avatarColor" data-value="${id}" aria-label="${label}" aria-pressed="${currentSettings.avatarColor === id}" title="${label}"><i></i></button>`).join('');
  const fonts = choice('avatarFont', AVATAR_FONTS, currentSettings.avatarFont || 'schlicht', t('Schrift', 'Font'));
  return section('', card(`<div class="st-profile-header" data-anchor="avatar">${avatar(name || '?', true, currentSettings)}
    <div class="st-profile-intro"><b>${esc(name || t('Dein Name', 'Your name'))}</b><small>${esc(currentSettings.occupation || t('Dein Profil', 'Your profile'))}</small></div>
    <div class="st-profile-look"><span class="st-avatar-choice" role="group" aria-label="${t('Farbe', 'Color')}">${colors}</span>${fonts}</div></div>${nameFields()}`), 'about-you-profile')
    + renderPersonal();
}

/** Files an Orbi could not hand to the Mac yet; the user decides, nothing goes on its own. */
function macMovesSection() {
  const rows = macMoveRows(cache.macMoves).map(({ id, title, text, actions }) => listRow({ title, text, end: actions.map(([act, label, kind]) => button(label, `data-mac-move="${act}" data-id="${esc(id)}"`, kind)).join('') })).join('');
  return rows ? section(t('Noch nicht auf dem Mac', 'Not on your Mac yet'), card(rows), 'mac-moves') : '';
}

async function macMove(act, id) {
  const path = `mac-moves/${encodeURIComponent(id)}`;
  if (act === 'delete' && !await confirmDialog({ run: () => api(path, 'DELETE'), title: t('Datei löschen?', 'Delete the file?'), text: t('Ihr Orbi ist gelöscht und sie ist nicht auf deinem Mac. Danach ist sie weg.', 'Its Orbi is deleted and it is not on your Mac. After this it is gone.'), confirm: t('Löschen', 'Delete'), danger: true })) return;
  if (act === 'cancel') {
    const { name } = await api(`${path}/cancel`, 'POST');
    toast(t(`Bleibt beim Orbi: ${name}`, `Stays with the Orbi: ${name}`));
  }
  else if (act !== 'delete') { await api(`${path}/retry`, 'POST'); toast(t('Wird gesendet, sobald der Mac verbunden ist.', 'Will be sent once your Mac is connected.')); }
  await loadPage('general');
}

function renderGeneral() {
  const server = onThisMac()
    ? listRow({ title: t('OrbitBot läuft auf diesem Mac', 'OrbitBot runs on this Mac'), text: t('Deine Orbis arbeiten, solange er wach ist.', 'Your Orbis work while it is awake.'), end: hasNative() ? button(t('Wechseln', 'Change'), 'data-action="change-server"') : '' })
      + (cache.native.bridgeError ? listRow({ icon: 'alert', title: t('Mac-Steuerung', 'Mac control'), text: cache.native.bridgeError }) : '')
    : hasNative()
    ? listRow({ title: 'Server', text: host(), end: button(t('Server wechseln', 'Change server'), 'data-action="change-server"') })
      + (cache.native.bridgeError ? listRow({ icon: 'alert', title: t('Mac-Steuerung', 'Mac control'), text: cache.native.bridgeError }) : '')
    : listRow({ title: 'Server', text: host(), end: button(t('Adresse kopieren', 'Copy address'), 'data-action="copy-server"') });
  const n = currentSettings.notifications || {};
  const checkin = cache.checkin;
  const notify = !!n.enabled && !!(n.direct || n.group || n.routine || n.approval);
  const mac = hasNative()
    ? (typeof cache.native.macAccess === 'boolean' ? listRow({ title: t('Orbis dürfen diesen Mac nutzen', 'Orbis may use this Mac'), text: t('Ausgeschaltet kommt kein Orbi an deinen Mac.', 'When this is off, no Orbi can reach your Mac.'), end: toggleSwitch('native.macAccess', cache.native.macAccess, t('Orbis dürfen diesen Mac nutzen', 'Orbis may use this Mac')) }) : '')
      + listRow({ title: t('Im Hintergrund weiterarbeiten', 'Keep working in the background'), text: t('Auch bei geschlossenem Fenster.', 'Even when the window is closed.'), end: toggleSwitch('native.backgroundWork', cache.native.backgroundWork, t('Im Hintergrund weiterarbeiten', 'Keep working in the background')) })
      + listRow({ title: t('Beim Anmelden öffnen', 'Open at login'), end: toggleSwitch('native.openAtLogin', cache.native.openAtLogin, t('Beim Anmelden öffnen', 'Open at login')) })
    : '';
  return section(t('Darstellung', 'Appearance'), card(
    listRow({ title: t('Hell oder dunkel', 'Light or dark'), end: choice('theme', [['light', t('Hell', 'Light')], ['dark', t('Dunkel', 'Dark')], ['system', 'System']], currentSettings.theme, t('Hell oder dunkel', 'Light or dark')) })
    + listRow({ title: t('Sprache', 'Language'), end: dropdownHtml({
      id: 'settingsLanguage', className: 'st-choice', label: t('Sprache', 'Language'), search: t('Sprache suchen', 'Search languages'),
      options: [
        ['system', t('Wie das System', 'Same as the system')],
        { value: 'de', label: t('Deutsch', 'German'), search: t('German', 'Deutsch') },
        { value: 'en', label: t('Englisch', 'English'), search: t('English', 'Englisch') },
      ],
      value: languageChoice(),
    }) })
    + listRow({ title: t('Bewegung reduzieren', 'Reduce motion'), end: toggleSwitch('reduceMotion', currentSettings.reduceMotion === 'on', t('Bewegung reduzieren', 'Reduce motion')) }),
  ), 'look')
    + runSection()
    + section(t('Benachrichtigungen', 'Notifications'), card(
      listRow({ title: t('Hinweise von Orbis', 'Alerts from Orbis'), text: t('Wenn ein Orbi fertig ist oder dich braucht, mit Ton.', 'When an Orbi is done or needs you, with sound.'), end: toggleSwitch('notify', notify, t('Benachrichtigungen', 'Notifications')) })
      + (silenced() ? listRow({ icon: 'alert', title: t('In macOS nicht erlaubt', 'Not allowed in macOS'), text: t('Solange macOS Benachrichtigungen von OrbitBot nicht erlaubt, kommt keine an.', 'As long as macOS does not allow notifications from OrbitBot, none arrive.'), end: button(t('Erlauben', 'Allow'), 'data-permission="notifications"') }) : '')
      + listRow({ title: t('Proaktiv', 'Proactive'), text: t('Meldet sich von selbst und räumt nachts das Gedächtnis auf. Verbraucht etwas von deinem Limit.', 'Reaches out on its own and tidies memory at night. Uses a little of your limit.'), end: toggleSwitch('checkin.enabled', checkin?.enabled, t('Proaktiv', 'Proactive'), !checkin) }),
    ), 'notifications')
    + section(t('App', 'App'), card(mac + server + versionRow() + updateRows()), 'app')
    + macMovesSection()
    + section('', card(listRow({ title: t('Einstellungen zurücksetzen', 'Reset settings'), text: RESET_TEXT, end: button(t('Zurücksetzen', 'Reset'), 'data-action="reset-settings"', 'danger quiet') })), 'reset');
}

// How many Orbis work at once (server: run_limit.rs). The number typed or stepped to counts on the screen right
// away and is saved after a short pause, so that holding a button sends one request. Nothing here repaints the
// page meanwhile: a button being held would be swapped under the pointer.
let runStepper = null, runDraft = null, runTimer = 0, runFailed = false;
const runValue = info => runDraft ?? currentSettings.maxConcurrentRuns ?? info.serverDefault;
const runWarning = (info, value) => (info.warnAbove && value > info.warnAbove
  ? `<div class="st-hint">${svg('alert', 16)}<span class="st-text"><b>${t('Das ist viel für den Computer deiner Orbis', 'That is a lot for the computer your Orbis run on')}</b><small>${t('Er kann dann langsam werden und Aufgaben können abbrechen. Du kannst die Zahl trotzdem so lassen.', 'It may get slow and tasks may fail. You can keep the number anyway.')}</small></span></div>`
  : '');
const runAdvice = (info, value) => (!info.recommended ? ''
  : value === info.recommended
    ? `<small class="st-run-mark">${t('Das ist die empfohlene Zahl', 'This is the recommended number')}</small>`
    : `<button type="button" class="btn small" data-action="run-recommended">${t(`Empfohlen: ${info.recommended}`, `Recommended: ${info.recommended}`)}</button>`);

// The section stands from the start at its full height: the answer only fills it, so nothing below moves.
const runRow = (text, end, advice = '') => `<div class="st-row st-run"><span class="st-text"><b>${t('Gleichzeitig arbeiten', 'Working at once')}</b><small>${text}</small><span class="st-run-advice">${advice}</span></span><span class="st-end">${end}</span></div>`;
const RUN_TEXT = t('So viele Orbis arbeiten höchstens zur selben Zeit, die anderen warten.', 'At most this many Orbis work at the same time, the others wait.');

function runSection() {
  const info = cache.runLimit;
  if (!info) {
    const row = runFailed
      ? runRow(t('Die Zahl konnte nicht geladen werden.', 'The number could not be loaded.'), button(t('Erneut versuchen', 'Try again'), 'data-action="run-retry"', 'small'))
      : runRow(`${RUN_TEXT} ${t('Der Computer deiner Orbis wird gerade geprüft …', 'Checking the computer your Orbis run on …')}`, loadingRing());
    return section('Orbis', `${card(row)}<div class="st-run-note" role="status"></div>`, 'runs');
  }
  const value = runValue(info);
  const machine = info.cores ? t(` Der Computer deiner Orbis hat ${info.cores} ${info.cores === 1 ? 'Kern' : 'Kerne'} und ${info.memoryGb} GB Arbeitsspeicher.`, ` The computer your Orbis run on has ${info.cores} ${info.cores === 1 ? 'core' : 'cores'} and ${info.memoryGb} GB of memory.`) : '';
  const stepper = numberStepperHtml({ id: 'settingsRunLimit', value, minValue: 1, locale, ariaLabel: t('Orbis, die gleichzeitig arbeiten', 'Orbis working at once') });
  return section('Orbis', `${card(runRow(`${RUN_TEXT}${machine}`, stepper, runAdvice(info, value)))}<div class="st-run-note" role="status">${runWarning(info, value)}</div>`, 'runs');
}

function hydrateRuns() {
  const el = content.querySelector('.st-run .number-stepper');
  runStepper = el ? hydrateNumberStepper(el, { onChange: chooseRuns }) : null;
}

/** Fills only this section: the rest of the page stays where it is. */
function paintRuns() {
  const old = content.querySelector('[data-anchor="runs"]');
  if (!old) return;
  const focused = old.contains(document.activeElement);
  runStepper?.destroy();
  old.outerHTML = runSection();
  hydrateRuns();
  if (focused) content.querySelector('#settingsRunLimit, [data-action="run-retry"]')?.focus({ preventScroll: true });
}

/** Asked next to the page, not before it: the server asks the computer of the Orbis, which can be slow. */
async function loadRuns(valid) {
  runFailed = false;
  try {
    const info = await api('run-limit', 'GET', undefined, true);
    if (!valid()) return;
    cache.runLimit = info;
  } catch {
    if (!valid()) return;
    runFailed = true; // a number read before stays; without one the section offers to try again
  }
  paintRuns();
}

/** A new number: shown at once, saved shortly after. */
function chooseRuns(value) {
  runDraft = value;
  const info = cache.runLimit, advice = content.querySelector('.st-run-advice'), note = content.querySelector('.st-run-note');
  if (advice) advice.innerHTML = runAdvice(info, value);
  if (note) note.innerHTML = runWarning(info, value);
  clearTimeout(runTimer);
  runTimer = setTimeout(saveRuns, 600);
}

/** The page goes away: what saves itself a moment later, or when its field is left, is sent now. The answer is not awaited. */
window.addEventListener('pagehide', () => {
  const patch = runDraft === null ? {} : { maxConcurrentRuns: runDraft };
  for (const [selector, key] of [['[data-input-setting="name"]', 'name'], ['[data-input-setting="occupation"]', 'occupation']]) {
    const text = drafts.get(selector)?.trim();
    if (text !== undefined && text !== String(currentSettings?.[key] || '') && (text || key !== 'name')) patch[key] = text;
  }
  if (Object.keys(patch).length) fetch('/api/settings', { method: 'PUT', keepalive: true, headers: { 'content-type': 'application/json' }, body: JSON.stringify(patch) }).catch(() => {});
});

async function saveRuns() {
  const value = runDraft;
  try {
    currentSettings = await saveOwn({ maxConcurrentRuns: value });
    toast(t('Gespeichert', 'Saved'));
  } catch (error) {
    if (runDraft !== value) return; // a newer number is on its way
    // Closed or on another page by now: the band there would not say what failed (see guarded).
    if (currentPage === 'general' && root?.classList.contains('open')) pageError = germanError(error);
    else toast(`${t('Nicht gespeichert. ', 'Not saved. ')}${germanError(error)}`, true);
  }
  if (runDraft !== value) return;
  runDraft = null;
  if (pageError && currentPage === 'general' && root?.classList.contains('open')) render();
}

function brainSection() {
  const brain = currentSettings?.brain || '';
  const brainRow = listRow({
    icon: 'folder', title: t('Second Brain verbinden', 'Connect Second Brain'),
    text: brainPicking ? t('Auf deinem Mac ist jetzt ein Ordner-Fenster offen. Wähle dort deinen Brain-Ordner oder klick auf „Abbrechen“.', 'A folder window is now open on your Mac. Choose your brain folder there or click “Cancel”.')
      : brain || t('Ein Ordner mit deinen Notizen auf dem Mac.', 'A folder with your notes on the Mac.'),
    end: button(brainBusy ? t('Wird gewählt …', 'Choosing …') : t('Ordner wählen', 'Choose folder'), `data-action="brain-pick" ${brainBusy ? 'disabled aria-busy="true"' : ''}`, 'small')
      + (brain ? button(t('Trennen', 'Disconnect'), `data-action="brain-clear" ${brainBusy ? 'disabled' : ''}`, 'small danger quiet') : ''),
  });
  // With a folder the notes can be read right here, read only (the Orbis write through `botctl brain`).
  const viewRow = brain ? `<button type="button" class="st-row" data-action="brain-view">${svg('book', 16)}<span class="st-text"><b>${t('Notizen ansehen', 'View notes')}</b><small>${t('Liste, Suche und Lesen – ändern kannst du sie nur auf dem Mac.', 'List, search and read – you change them only on the Mac.')}</small></span>${svg('chevr', 16)}</button>` : '';
  return section(t('Second Brain', 'Second Brain'), card(brainRow + viewRow), 'brain'); // one short point: the folder row says all there is
}

function renderKnowledge() {
  const memories = bots().map(bot => `<button type="button" class="st-row" data-memory-bot="${esc(bot.id)}">${orbOf(bot, 32)}<span class="st-text"><b>${esc(bot.name)}</b></span>${svg('chevr', 16)}</button>`).join('');
  const summary = bots().length ? section(t('Zusammenfassung', 'Summary'), card(summaryRow()), 'summary') : '';
  return summary + brainSection()
    + section(t('Gedächtnis', 'Memory'), `<p class="st-hint-text">${t('Was sich jeder Orbi aus euren Gesprächen gemerkt hat.', 'What each Orbi remembers from your conversations.')}</p>${card(memories || listRow({ title: t('Noch keine Orbis', 'No Orbis yet') }))}${upkeepCard()}`, 'memory');
}

/** What the nightly upkeep (ADR 41, part of "Proaktiv") removed comes back from here. */
function upkeepCard() {
  return card(`<button type="button" class="st-row" data-action="memory-trash">${svg('trash', 16)}<span class="st-text"><b>${t('Aussortiert', 'Removed')}</b><small>${t('30 Tage lang zurückholen oder gleich löschen.', 'Bring back for 30 days, or delete right away.')}</small></span>${svg('chevr', 16)}</button>`);
}

const trashReason = reason => reason === 'duplicate' ? t('Doppelt', 'Doubled') : t('Erledigt', 'Done');
const plainEntry = text => String(text || '').replace(/^\s*(?:[-*+]|\d+\.)\s+/, '');

/** What the upkeep removed, newest first, each with "Zurückholen". */
function openMemoryTrash() {
  const dialog = modal({ title: t('Aussortiert', 'Removed'), className: 'st-memory st-trash', body: '<div class="st-memory-body" data-trash-body></div>', foot: `<button type="button" class="btn primary" data-close>${t('Fertig', 'Done')}</button>` });
  const box = dialog.card.querySelector('[data-trash-body]');
  const fill = html => {
    const held = box.contains(document.activeElement) || document.activeElement === document.body;
    box.innerHTML = html;
    if (held) { dialog.card.tabIndex = -1; dialog.card.focus({ preventScroll: true }); } // the pressed button is gone: the keyboard stays in the dialog
  };
  const show = ({ entries }) => {
    const day = 24 * 60 * 60 * 1000;
    const rows = (entries || []).map(entry => {
      const days = Math.max(1, Math.ceil((entry.expiresAt - Date.now()) / day));
      const whose = entry.bot ? entry.name || t('Orbi', 'Orbi') : t('Über dich', 'About you');
      return listRow({
        title: plainEntry(entry.text),
        text: [
          `${whose} · ${trashReason(entry.reason)} · ${days === 1 ? t('noch 1 Tag', '1 day left') : t(`noch ${days} Tage`, `${days} days left`)}`,
          entry.replacement && entry.replacement !== entry.text ? t(`Dafür steht jetzt: ${plainEntry(entry.replacement)}`, `Now it says: ${plainEntry(entry.replacement)}`) : '',
        ],
        end: button(t('Zurückholen', 'Bring back'), `data-restore="${entry.id}"`, 'small')
          + button(t('Löschen', 'Delete'), `data-forget="${entry.id}"`, 'small danger quiet'),
      });
    }).join('');
    fill(rows ? card(rows) : `<p class="st-hint-text" role="status">${t('Noch nichts aussortiert.', 'Nothing has been removed yet.')}</p>`);
  };
  const failed = error => toast(germanError(error, t('Das hat nicht geklappt. Versuch es noch einmal.', 'That did not work. Try again.')), true);
  const load = async () => {
    fill(`<p class="st-load" role="status">${loadingRing()}${t('Wird geladen …', 'Loading …')}</p>`);
    try { show(await ask('memory/trash')); }
    catch (error) { fill(errorBand(germanError(error, t('Die Liste konnte nicht geladen werden.', 'The list could not be loaded.')), 'trash-again')); }
  };
  dialog.card.addEventListener('click', async event => {
    if (event.target.closest('[data-action="trash-again"]')) { load(); return; }
    const forget = event.target.closest('[data-forget]'); // off only once the deletion runs: after "Abbrechen" the focus comes back to it
    if (forget && !forget.disabled) {
      let left;
      try {
        if (!await confirmDialog({ run: async () => { forget.disabled = true; left = await ask(`memory/trash/${forget.dataset.forget}`, 'DELETE'); }, title: t('Endgültig löschen?', 'Delete for good?'), text: t('Dieser Eintrag lässt sich danach nicht mehr zurückholen.', 'You cannot bring this entry back afterwards.'), confirm: t('Löschen', 'Delete'), danger: true })) return;
        show(left);
      }
      catch (error) {
        forget.disabled = false; failed(error);
        if (document.activeElement === document.body) forget.focus({ preventScroll: true });
      }
      return;
    }
    const restore = event.target.closest('[data-restore]');
    if (!restore || restore.disabled) return;
    setBusy(restore);
    try {
      show(await ask(`memory/trash/${restore.dataset.restore}/restore`, 'POST', {}));
      toast(t('Zurückgeholt', 'Brought back'));
    } catch (error) { setBusy(restore, false); failed(error); if (error?.code === 'memory_entry_gone') await load(); }
  });
  load();
}

// ---------------------------------------------------------------- Wissen: one Orbi's memory, and a summary of all

/** A date at the start of an entry ("2026-12-01: …", "12.12.2026 – …") stands apart, like a margin note. */
const DATED = /^\[?(\d{4}-\d{2}-\d{2}|\d{1,2}\.\d{1,2}\.(?:\d{2,4})?)\]?(?:\s*[:–—-]\s*|\s+)(.+)$/;
function dated(title) {
  const match = String(title).match(DATED);
  if (!match) return { title, date: '' };
  const iso = match[1].match(/^(\d{4})-(\d{2})-(\d{2})$/);
  const date = iso ? new Date(+iso[1], +iso[2] - 1, +iso[3]).toLocaleDateString(locale, { day: 'numeric', month: 'short', year: 'numeric' }) : match[1];
  return { title: match[2], date };
}
const entriesHtml = entries => `<div class="oo-list oo-entries st-entries">${entries.map(entry => {
  const { title, date } = dated(entry.title);
  return `<div class="oo-entry"><b>${esc(title)}</b>${entry.sub || date ? `<small>${esc([entry.sub, date].filter(Boolean).join(' · '))}</small>` : ''}</div>`;
}).join('')}</div>`;
const entryGroup = (title, entries) => entries.length ? `<h3>${esc(title)}</h3>${card(entriesHtml(entries))}` : '';

/** The Orbi's memory in a window, over the settings or (from the search) over the chat: a head in the Orbi's colour, a few
 *  lines of what it knows, and the single memories folded away below. The sentences come from the last summary of all
 *  (`orbis`); without them the job and the newest entries stand in. */
async function openMemory(botId) {
  const bot = bots().find(item => item.id === botId) || { id: botId };
  const name = botName(botId);
  const job = String(bot.job || '').trim();
  const head = line => `<div class="st-mem-head" data-css="--tint:${tintOf(bot)}">${orbOf(bot, 88)}<div><p class="st-mem-name" aria-hidden="true">${esc(name)}</p>${line ? `<p>${esc(line)}</p>` : ''}</div></div>`;
  const dialog = modal({ title: t(`Gedächtnis von ${name}`, `${name}'s memory`), className: 'st-memory st-orbi', body: `${head(job)}<div class="st-memory-body" data-memory-body><p class="st-load" role="status">${loadingRing()}${t('Wird geladen …', 'Loading …')}</p></div>`, foot: `<button type="button" class="btn primary" data-close>${t('Fertig', 'Done')}</button>` });
  applyCss(dialog.card);
  mountAll(dialog.card);
  const box = dialog.card.querySelector('[data-memory-body]');
  try {
    const [result, summary] = await Promise.all([ask(`bots/${botId}/memory`), api('memory/summary', 'GET', undefined, true).catch(() => null)]);
    if (!dialog.card.isConnected) return;
    const known = summary?.last?.orbis?.find(entry => entry.botId === botId);
    // The summary's text only while nothing changed in the memory since it was read; else the entries themselves.
    const fresh = known?.text && !(result.changedAt > (summary.last.readAt ?? summary.last.at));
    const own = memoryEntries(result.text);
    const about = memoryEntries(result.user);
    const count = own.length + about.length;
    const done = t('Erledigt', 'Done');
    const plain = entry => dated(entry.title).title;
    const open = own.filter(entry => entry.sub !== done), finished = own.filter(entry => entry.sub === done).reverse();
    const line = (icon, title, text = '') => `<li class="st-know"><span class="st-know-icon" aria-hidden="true">${svg(icon, 16)}</span><div><b>${esc(title)}</b>${text ? `<p>${esc(text)}</p>` : ''}</div></li>`;
    const lines = (fresh ? line('sparkle', t(`Das weiß ${name}`, `What ${name} knows`), known.text)
      : open.slice(0, 2).map(entry => line(skillIcon(plain(entry)) || 'sparkle', plain(entry))).join(''))
      + (about.length ? line('shield', t('Über dich', 'About you'), about.slice(0, 3).map(plain).join(' · ')) : '')
      + (finished.length ? line('check', t(`Zuletzt: ${plain(finished[0])}`, `Lately: ${plain(finished[0])}`), finished[1] ? t(`Davor: ${plain(finished[1])}`, `Before that: ${plain(finished[1])}`) : '') : '');
    const html = (lines ? `<ul class="st-knows">${lines}</ul>` : `<p class="st-hint-text">${t(`${esc(name)} hat sich noch nichts gemerkt. Sag im Chat zum Beispiel: Merk dir, dass ich vegetarisch esse.`, `${esc(name)} has not remembered anything yet. Say in the chat, for example: Remember that I eat vegetarian.`)}</p>`)
      + (count ? `<details class="st-details"><summary>${svg('chevr', 16)}<span>${t('Einzelne Einträge', 'Single entries')}</span><i>${number(count)}</i></summary><div class="st-details-body">${entryGroup(t(`Das hat sich ${name} gemerkt`, `What ${name} remembers`), own)}${entryGroup(t('Über dich (wissen alle Orbis)', 'About you (all Orbis know this)'), about)}</div></details>` : '');
    // The head stays (the Orbi does not blink out): only its sentence changes, and the window grows to what arrived.
    const figure = dialog.card.querySelector('.st-mem-head > .orbi');
    glideHeight(dialog.card, () => {
      if (known?.line) sayInHead(dialog.card.querySelector('.st-mem-head > div'), known.line);
      box.innerHTML = html;
      box.querySelector(':scope > .st-details')?.style.setProperty('--n', Math.min(box.querySelectorAll('.st-knows > .st-know').length, 5) + 1);
    });
    liven(figure?._orbi);
  } catch (error) {
    if (!dialog.card.isConnected) return;
    glideHeight(dialog.card, () => { box.innerHTML = errorBand(germanError(error, t('Das Gedächtnis konnte nicht geladen werden.', 'The memory could not be loaded.')), 'memory-again'); });
    box.querySelector('[data-action="memory-again"]').addEventListener('click', () => { dialog.close(); openMemory(botId); });
  }
}

/** Puts the sentence under the name in the head of an Orbi's window, and fades it in when it is a new one. */
function sayInHead(column, line) {
  let text = column.querySelector('p:not(.st-mem-name)');
  if (text?.textContent === line) return;
  if (!text) text = column.appendChild(document.createElement('p'));
  text.textContent = line;
  if (!reducedMotion()) text.animate({ opacity: [0, 1] }, { duration: ms(150), easing: curve('orbit-ease') });
}

// ---------------------------------------------------------------- Wissen: the notes in the Brain folder, read only

const noteName = path => path.split('/').pop().replace(/\.md$/i, '');
const noteFolder = path => path.includes('/') ? path.slice(0, path.lastIndexOf('/')) : '';
const brainError = error => error?.code === 'brain_offline'
  ? t('Der Mac ist gerade nicht verbunden. Öffne die OrbitBot-App auf dem Mac und versuch es noch einmal.', 'Your Mac is not connected right now. Open the OrbitBot app on the Mac and try again.')
  : germanError(error, t('Die Notizen konnten nicht geladen werden.', 'The notes could not be loaded.'));

/** The connected Brain folder in a window over the settings: every note, a search through them and one note as Markdown. Nothing is written. */
function openBrainNotes() {
  const folder = currentSettings?.brain || '';
  const dialog = modal({
    title: t('Notizen im Brain', 'Notes in the brain'), className: 'st-brain wide',
    body: `<p class="st-summary-meta">${esc(folder)} · ${t('nur lesen', 'read only')}</p><div class="st-brain-search" data-brain-search></div><div class="st-brain-body" data-brain-body></div>`,
    foot: `<button type="button" class="btn primary" data-close>${t('Fertig', 'Done')}</button>`,
  });
  const box = dialog.card.querySelector('[data-brain-body]');
  const head = dialog.card.querySelector('[data-brain-search]');
  let notes = null, more = false, query = '', reads = 0, timer = 0, listScroll = 0;
  const loading = text => { box.innerHTML = `<p class="st-load" role="status">${loadingRing()}${esc(text)}</p>`; };
  const failed = error => { box.innerHTML = errorBand(brainError(error), 'brain-again'); };
  const row = (path, sub) => `<button type="button" class="st-row" data-brain-note="${esc(path)}">${svg('fileText', 16)}<span class="st-text"><b>${esc(noteName(path))}</b>${sub ? `<small>${esc(sub)}</small>` : ''}</span>${svg('chevr', 16)}</button>`;
  const showList = () => {
    if (!notes.length) { box.innerHTML = `<p class="st-hint-text">${t('In diesem Ordner liegen noch keine Notizen (.md).', 'There are no notes (.md) in this folder yet.')}</p>`; return; }
    box.innerHTML = `<p class="st-hint-text" role="status">${more ? t(`Die ersten ${number(notes.length)} Notizen. Den Rest findest du über die Suche.`, `The first ${number(notes.length)} notes. Find the rest with the search.`) : t(`${number(notes.length)} ${notes.length === 1 ? 'Notiz' : 'Notizen'}`, `${number(notes.length)} ${notes.length === 1 ? 'note' : 'notes'}`)}</p>${card(notes.map(path => row(path, noteFolder(path))).join(''))}`;
    box.scrollTop = listScroll;
  };
  const showHits = (hits, cut) => {
    const first = new Map();
    for (const hit of hits) if (!first.has(hit.path) || (!first.get(hit.path).text && hit.text)) first.set(hit.path, hit);
    box.innerHTML = first.size
      ? `<p class="st-hint-text" role="status">${cut
        ? t(`Die ersten Treffer mit „${esc(query)}“. Such genauer, um alle zu sehen.`, `The first hits with “${esc(query)}”. Search more precisely to see all.`)
        : t(`${number(first.size)} ${first.size === 1 ? 'Notiz' : 'Notizen'} mit „${esc(query)}“`, `${number(first.size)} ${first.size === 1 ? 'note' : 'notes'} with “${esc(query)}”`)}</p>${card([...first.values()].map(hit => row(hit.path, hit.text ? hit.text.trim() : noteFolder(hit.path))).join(''))}`
      : `<p class="st-hint-text" role="status">${t(`Keine Notiz mit „${esc(query)}“.`, `No note with “${esc(query)}”.`)}</p>`;
  };
  const showNotes = async () => {
    const read = ++reads;
    head.hidden = false;
    if (!query && notes) { showList(); return; }
    loading(query ? t('Wird gesucht …', 'Searching …') : t('Wird geladen …', 'Loading …'));
    try {
      const result = await ask(query ? `brain/notes?q=${encodeURIComponent(query)}` : 'brain/notes');
      if (read !== reads) return;
      if (query) showHits(result.hits || [], !!result.more);
      else { notes = [...(result.notes || [])].sort((a, b) => a.localeCompare(b, locale, { sensitivity: 'base' })); more = !!result.more; showList(); }
    } catch (error) { if (read === reads) failed(error); }
  };
  const openNote = async path => {
    const read = ++reads;
    if (!query) listScroll = box.scrollTop;
    // A search typed just before the click would replace the note with its hits: it counts now.
    clearTimeout(timer);
    query = head.querySelector('input')?.value.trim() ?? query;
    head.hidden = true;
    const top = `<button type="button" class="btn quiet small st-brain-back" data-brain-back>${svg('chevl', 14)} ${t('Alle Notizen', 'All notes')}</button><h3 class="st-brain-title">${esc(noteName(path))}</h3>${noteFolder(path) ? `<p class="st-summary-meta">${esc(noteFolder(path))}</p>` : ''}`;
    box.innerHTML = `${top}<p class="st-load" role="status">${loadingRing()}${t('Wird geladen …', 'Loading …')}</p>`;
    box.scrollTop = 0;
    try {
      const { text, cut } = await ask(`brain/note?path=${encodeURIComponent(path)}`);
      if (read !== reads) return;
      const start = cut ? `<p class="st-hint-text" role="status">${t('Die Notiz ist sehr lang. Hier steht ihr Anfang, ganz liest du sie auf dem Mac.', 'This note is very long. Here is its start; read all of it on the Mac.')}</p>` : '';
      box.innerHTML = `${top}${start}<div class="st-summary-body">${text.trim() ? markdownHtml(frontMatterAsCode(text)) : `<p class="st-hint-text">${t('Diese Notiz ist leer.', 'This note is empty.')}</p>`}</div>`;
    } catch (error) {
      if (read !== reads) return;
      box.innerHTML = `${top}<p class="st-hint-text" role="alert">${esc(brainError(error))}</p>`;
    }
    box.querySelector('[data-brain-back]')?.focus();
  };
  head.append(searchField({ placeholder: t('In den Notizen suchen', 'Search the notes'), onInput: value => {
    clearTimeout(timer);
    timer = setTimeout(() => { query = value.trim(); showNotes(); }, 250);
  } }));
  dialog.card.addEventListener('click', event => {
    const note = event.target.closest('[data-brain-note]');
    if (note) openNote(note.dataset.brainNote);
    else if (event.target.closest('[data-brain-back]')) showNotes();
    else if (event.target.closest('[data-action="brain-again"]')) showNotes();
  });
  dialog.closed.then(() => { clearTimeout(timer); reads++; });
  showNotes();
}

// ---------------------------------------------------------------- Wissen: one summary of all Orbis, written in the background

/** `GET /api/memory/summary`: `{running, startedAt, error, last}`; `last` is `{text, model, harness, at}` or null. Null before the first read. */
let summaryState = null;
let summaryStarting = false; // the start request is on its way
let summaryNotice = null; // the "being created" window while it is open
let summaryReads = 0;
const summaryRunning = () => summaryStarting || !!summaryState?.running;

const summaryDate = at => new Intl.DateTimeFormat(lang === 'en' ? 'en-GB' : 'de-DE', { dateStyle: 'long', timeStyle: 'short' }).format(new Date(at));

function summaryRow() {
  const last = summaryState?.last, running = summaryRunning();
  const text = running ? t('Wird im Hintergrund erstellt. Du kannst die Seite verlassen.', 'Being created in the background. You can leave this page.')
    : last?.at ? t(`Zuletzt erstellt am ${summaryDate(last.at)}.`, `Last created on ${summaryDate(last.at)}.`)
      : t('Kurz und vollständig: was deine Orbis über dich und eure Arbeit wissen.', 'Short and complete: what your Orbis know about you and your work.');
  const start = running ? button(t('Wird erstellt …', 'Creating …'), 'data-action="memory-summary" disabled aria-busy="true"', 'primary')
    : button(last ? t('Neu erstellen', 'Create new') : t('Zusammenfassen', 'Summarize'), 'data-action="memory-summary"', 'primary');
  return `<div class="st-row st-summary-row"><span class="st-cluster" aria-hidden="true">${bots().slice(0, 3).map(bot => orbOf(bot, 30)).join('')}</span><span class="st-text"><b>${t('Alle Orbis zusammenfassen', 'Summarize all Orbis')}</b><small>${esc(text)}</small></span><span class="st-end">${(last ? button(t('Letzte ansehen', 'View last'), 'data-action="memory-summary-last"') : '') + start}</span></div>`;
}

const summaryInterrupted = () => t('Die Zusammenfassung wurde unterbrochen. Starte sie neu.', 'The summary was interrupted. Start it again.');

/**
 * The row follows the server. A run this window watched ends with its error, or with its result (shown in the "being created"
 * window while that is open). Only a summary made since the run started is its result: after a restart of the server during
 * the run there is none, only the older one, and the run counts as interrupted.
 */
function applySummary(state) {
  const before = summaryState;
  summaryState = state;
  if (before?.running && !state.running) {
    const made = !!state.last && (before.startedAt == null || state.last.at >= before.startedAt);
    if (state.error || !made) {
      summaryNotice?.close();
      const known = state.error && state.error.code !== 'summary_interrupted';
      toast(known ? germanError({ code: state.error.code, message: state.error.error }) : summaryInterrupted(), true);
    } else if (summaryNotice) {
      summaryNotice.close();
      openSummaryResult(state.last);
    }
  }
  if (root?.classList.contains('open') && currentPage === 'knowledge') render();
}

async function loadSummary() {
  const read = ++summaryReads;
  try {
    const state = await api('memory/summary', 'GET', undefined, true);
    if (read === summaryReads) applySummary(state);
  } catch {} // a failed read keeps the row as it was
}

/** The Markdown cut at its "## " headings: [{title, body}]; text before the first one has no title. */
function summaryTopics(text) {
  const topics = [];
  let inCode = false;
  for (const line of String(text || '').split('\n')) {
    if (line.startsWith('```')) inCode = !inCode;
    const heading = !inCode && line.match(/^##\s+(.+)$/);
    if (heading) topics.push({ title: heading[1].trim(), body: '' });
    else {
      if (!topics.length) { if (!line.trim()) continue; topics.push({ title: '', body: '' }); }
      topics[topics.length - 1].body += `${line}\n`;
    }
  }
  return topics;
}

/** The last summary as a portrait of the user: who they are in a few sentences, what matters now, and a line per Orbi.
 *  The other topics are folded away below the Orbis. A summary from before `orbis` shows their jobs. */
function openSummaryResult(last) {
  const made = [last.at ? t(`Erstellt am ${summaryDate(last.at)}`, `Created on ${summaryDate(last.at)}`) : '', last.model ? t(`mit ${modelName({ id: last.model })}`, `with ${modelName({ id: last.model })}`) : ''].filter(Boolean).join(' ');
  const topics = summaryTopics(last.text);
  const you = topics.find(topic => /über dich|about you/i.test(topic.title));
  const prose = body => `<div class="st-summary-body">${markdownHtml(body.trim())}</div>`;
  const rest = topics.filter(topic => topic !== you)
    .map(({ title, body }) => `<section>${title ? `<h2>${esc(title)}</h2>` : ''}${prose(body)}</section>`).join('');
  // A summary without any of the parts above has nothing else to show: its text stays open.
  const more = rest && (you || last.now) ? `<details class="st-details"><summary>${svg('chevr', 16)}<span>${t('Mehr', 'More')}</span></summary><div class="st-details-body">${rest}</div></details>` : rest;
  const rows = bots().map(bot => {
    const line = String(last.orbis?.find(entry => entry.botId === bot.id)?.line || '');
    const job = String(bot.job || '').trim();
    // The server's sentence starts with its verb, so the name leads it; a job is the user's own words and stays as written.
    const said = line ? line[0].toLocaleLowerCase(locale) + line.slice(1) : job;
    return said ? `<li>${orbOf(bot, 40)}<p><b>${esc(bot.name)}</b> <span>${esc(said)}</span></p></li>` : '';
  }).join('');
  const dialog = modal({
    title: t('Das bist du', 'This is you'), className: 'st-summary',
    body: `<div class="st-summary-scroll">${you ? `<div class="st-you">${prose(you.body)}</div>` : ''}${last.now ? `<p class="st-now">${esc(last.now)}</p>` : ''}${rows ? `<ul class="st-portrait">${rows}</ul>` : ''}${more}${!topics.length && !last.now ? `<p class="st-hint-text">${t('Noch nichts gemerkt.', 'Nothing remembered yet.')}</p>` : ''}</div>`,
    foot: `${made ? `<span class="st-summary-meta">${esc(made)}</span>` : ''}<button type="button" class="btn" data-copy-summary>${svg('copy', 14)} ${t('Kopieren', 'Copy')}</button><button type="button" class="btn primary" data-close>${t('Fertig', 'Done')}</button>`,
  });
  mountAll(dialog.card);
  // The rows arrive one after the other (settings.css), and each Orbi looks up as its own row lands.
  const figures = [...dialog.card.querySelectorAll('.st-portrait > li > .orbi')].slice(0, 8);
  figures.forEach((figure, i) => { liven(figure._orbi, 'glance', .33 + i * .045); });
  dialog.card.querySelector('.st-summary-scroll > .st-details')?.style.setProperty('--n', figures.length + 1); // "Mehr" comes last
  const copy = dialog.card.querySelector('[data-copy-summary]');
  copy.addEventListener('click', async () => copyButton(copy, await copyText(last.text || '')));
}

/** Starts a summary on the server (POST /api/memory/summary). It runs on there when the window or the settings close. */
async function createSummary() {
  if (summaryRunning()) return;
  summaryStarting = true;
  if (currentPage === 'knowledge') render();
  try {
    const started = await api('memory/summary', 'POST', {}, true);
    summaryState = { ...summaryState, running: true, startedAt: started.startedAt, error: null };
    summaryNotice = modal({
      title: t('Zusammenfassung wird erstellt', 'Creating the summary'), className: 'st-summary-notice medium',
      body: `<p class="st-load" role="status">${loadingRing()}${t('Deine Orbis werden zusammengefasst. Das dauert meist ein bis zwei Minuten.', 'Your Orbis are being summarized. This usually takes one to two minutes.')}</p><p class="st-hint-text">${t('Du kannst dieses Fenster schließen und die Einstellungen verlassen: Die Zusammenfassung entsteht im Hintergrund weiter. Danach findest du sie hier unter „Letzte ansehen“.', 'You can close this window and leave the settings: the summary keeps being created in the background. Afterwards you find it here under “View last”.')}</p>`,
      foot: `<button type="button" class="btn primary" data-close>Okay</button>`,
      onClose: () => { summaryNotice = null; },
    });
  } catch (error) {
    if (error?.code !== 'summary_busy') toast(germanError(error), true); // busy: one runs already, the row shows it
  } finally {
    summaryStarting = false;
    await loadSummary();
  }
}

// Start and end of a run, from this window or another one. The event carries no text; the text is read.
onServerEvent(value => { if (value?.type === 'memory_summary') loadSummary(); });
// The stream was down: a run may have ended meanwhile.
window.addEventListener('orbit:resync', () => { if (summaryState?.running || (root?.classList.contains('open') && currentPage === 'knowledge')) loadSummary(); });

function renderPersonal() {
  const instructions = cache.instructions;
  const reading = instructions === null; // the field looks empty until the text is there: say so
  return section(t('Antworten', 'Replies'), card(
    listRow({ title: t('Länge der Antworten', 'Length of replies'), text: t('Wie ausführlich deine Orbis antworten.', 'How detailed your Orbis reply.'), end: choice('replyLength', [['short', t('Kürzer', 'Shorter')], ['medium', 'Standard'], ['long', t('Länger', 'Longer')]], currentSettings.replyLength, t('Länge der Antworten', 'Length of replies')) }),
  ), 'about-you')
    + section(t('Gemeinsame Anweisungen', 'Shared instructions'), instructions === null && instructionsError ? errorBand(instructionsError, 'reload-page') : card(`<div class="st-instructions"><textarea data-instructions${reading ? ' disabled' : ''} maxlength="${INSTRUCTIONS_MAX}" aria-label="${t('Gemeinsame Anweisungen', 'Shared instructions')}" placeholder="${reading ? '' : t('Was sollen alle Orbis über dich und deine Arbeit wissen?', 'What should all Orbis know about you and your work?')}">${esc(instructions ?? '')}</textarea><div class="st-footer"><small id="settingsInstructionCount"${reading ? ' role="status"' : ''}>${reading ? loadingText() : instructionCount(instructions || '')}</small>${instructionsElsewhere && drafts.has('[data-instructions]') ? `<small data-instructions-elsewhere role="status">${t('In einem anderen Fenster geändert. „Speichern“ ersetzt den Text von dort.', 'Changed in another window. “Save” replaces the text from there.')}</small>` : ''}<button type="button" class="btn quiet" data-action="clear-instructions" ${instructions ? '' : 'disabled'}>${t('Feld leeren', 'Clear field')}</button><button type="button" class="btn primary" data-action="save-instructions" disabled>${t('Speichern', 'Save')}</button></div></div>`), 'instructions')
    ;
}

const instructionCount = text => t(`Wird an die Standard-Anweisungen aller Orbis angehängt. Bei Widersprüchen gilt dein Text. · ${number(text.length)} von ${number(INSTRUCTIONS_MAX)} Zeichen`, `Added to the default instructions of all Orbis. If they conflict, your text wins. · ${number(text.length)} of ${number(INSTRUCTIONS_MAX)} characters`);

// ---------------------------------------------------------------- Nutzung (Figma 05.08, 05.09)

function usageDays() {
  const count = usageRange === 'week' ? 7 : 30;
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  return Array.from({ length: count }, (_, index) => dayFrom(today, index - count + 1));
}
/** Midnight `days` calendar days from `day`: a day with a clock change has 23 or 25 hours. */
function dayFrom(day, days) {
  const next = new Date(day);
  next.setDate(next.getDate() + days);
  return next;
}

/** Takes the Mac app off this server, after a question; `signOut`: asked from the menu at the foot of the sidebar. */
async function changeServer({ signOut = false } = {}) {
  const [title, confirm] = signOut ? [t('Abmelden?', 'Sign out?'), t('Abmelden', 'Sign out')]
    : onThisMac() ? [t('Wechseln?', 'Change?'), t('Wechseln', 'Change')]
      : [t('Server wechseln?', 'Change server?'), t('Server wechseln', 'Change server')];
  if (!await confirmDialog({ title, text: onThisMac() ? t('Danach wählst du neu, wo OrbitBot läuft. Deine Orbis und Chats bleiben auf diesem Mac.', 'Then you choose again where OrbitBot runs. Your Orbis and chats stay on this Mac.') : t('OrbitBot trennt die App von diesem Server. Deine Orbis und Chats bleiben auf dem Server. Du kannst dich jederzeit wieder verbinden.', 'OrbitBot disconnects the app from this server. Your Orbis and chats stay on the server. You can reconnect at any time.'), confirm, danger: true })) return;
  try { await nativeInvoke('change_server'); }
  catch (error) { toast(germanError(error, signOut ? t('Das Abmelden hat nicht geklappt. Versuch es noch einmal.', 'Signing out did not work. Try again.') : t('Das Wechseln hat nicht geklappt. Versuch es noch einmal.', 'Switching did not work. Try again.')), true); }
}

/** The version, and the one of the Mac app when that is another: then the older of the two is due for an update. */
function versionRow() {
  const mac = cache.mac?.connected && cache.mac.version;
  return listRow({
    title: `Version ${RELEASE.version}`,
    text: [t(`Vom ${releaseDate()}`, `From ${releaseDate()}`), mac && mac !== RELEASE.version && t(`Deine Mac-App hat Version ${mac}. Bring beide auf den gleichen Stand.`, `Your Mac app is version ${mac}. Bring both to the same version.`)],
    end: button(t('Was ist neu?', 'What is new?'), 'data-action="whats-new"'),
  });
}

let lookedAt = 0; // when a look by hand last ended well: only then "up to date" is known for sure
/** The newer version of the Mac app (core/app-update.js); nothing in a browser and in an app that cannot update itself. */
function updateRow() {
  const update = appUpdates();
  if (!update) return '';
  const ready = update.state === 'ready' || update.state === 'move', loading = update.state === 'downloading' || update.state === 'preparing';
  const text = update.state === 'move' ? t(`Version ${update.version} ist da.`, `Version ${update.version} is here.`) : ready ? t(`Version ${update.version} ist bereit.`, `Version ${update.version} is ready.`)
    : loading ? updateLabel(update)
    : isLooking() ? t('Suche nach Updates …', 'Looking for updates …')
    : update.state === 'error' ? update.error
    : lookedAt ? t('OrbitBot ist auf dem neuesten Stand.', 'OrbitBot is up to date.')
    : t('Neue Versionen kommen von GitHub.', 'New versions come from GitHub.');
  const end = ready ? button(t('Aktualisieren', 'Update'), 'data-action="update-open"', 'primary')
    : button(t('Nach Updates suchen', 'Check for updates'), `data-action="update-look"${loading || isLooking() ? ' disabled aria-busy="true"' : ''}`);
  return listRow({ title: 'Updates', text, end, cls: 'st-update' });
}
const updateRows = () => {
  const row = updateRow();
  return row && row + (typeof cache.native.autoUpdates === 'boolean'
    ? listRow({ title: t('Updates automatisch laden', 'Load updates automatically'), text: t('OrbitBot sieht alle paar Stunden bei GitHub nach. Installiert wird erst, wenn du es sagst.', 'OrbitBot looks at GitHub every few hours. It installs only when you say so.'), end: toggleSwitch('native.autoUpdates', cache.native.autoUpdates, t('Updates automatisch laden', 'Load updates automatically')) }) : '');
};
/** Only this row changes while a version loads; the rest of the page stays as it is. */
onAppUpdates(() => {
  if (!root?.classList.contains('open') || currentPage !== 'general') return;
  const row = content.querySelector('.st-update');
  if (!row !== !appUpdates()) { render(); return; }
  if (!row) return;
  const focused = row.contains(document.activeElement);
  row.outerHTML = updateRow();
  if (focused) content.querySelector('.st-update .btn')?.focus({ preventScroll: true });
});

async function loadUsage() {
  const days = usageDays(), sequence = ++usageSequence;
  try {
    const [usage, limits] = await Promise.all([
      api(`usage?from=${days[0].getTime()}&to=${Date.now()}`, 'GET', undefined, true),
      api('provider-limits', 'GET', undefined, true).catch(() => null), // an older server has no limits
    ]);
    if (sequence !== usageSequence) return; // a newer request answers for the page
    cache.usage = usage;
    cache.limits = limits?.providers || null;
    if (loadError?.page === 'usage') loadError = null;
  } catch (error) { if (sequence === usageSequence) throw error; }
}

const WINDOW_NAMES = { session: t('Sitzung', 'Session'), week: t('Woche', 'Week'), month: t('Monat', 'Month') };
/** What is left of each provider: one bar per window, or plainly that it says nothing. */
function renderLimits() {
  if (!cache.limits?.length) return '';
  const when = at => new Date(at).toLocaleString(locale, { weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
  const renews = at => at ? t(`erneuert sich ${when(at)}`, `renews ${when(at)}`) : '';
  // Straight on the Mac only the programs it can have (as under Programme), and any other that has something to say.
  const mine = ['claude', 'codex', ...(store.get().serverState?.harnesses || [])];
  const known = cache.limits.filter(({ harness, windows, limitedUntil }) => !onThisMac() || mine.includes(harness) || windows?.length || limitedUntil);
  const rows = known.sort((a, b) => byOrder(a.harness, b.harness)).map(provider => {
    const name = harnessName(provider.harness);
    const until = provider.limitedUntil ? t(`Limit erreicht, weiter ${when(provider.limitedUntil)}`, `Limit reached, continues ${when(provider.limitedUntil)}`) : '';
    const bars = (provider.windows || []).map(window => {
      const left = Math.max(0, Math.min(100, Math.round(100 - window.usedPercent)));
      const label = window.label || WINDOW_NAMES[window.kind] || t('Limit', 'Limit');
      return `<div class="st-meter${left <= 10 ? ' low' : ''}"><div><span>${esc(label)}</span><b>${t(`${number(left)} % übrig`, `${number(left)} % left`)}</b></div><span class="st-bar" role="meter" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${left}" aria-label="${esc(t(`${name}, ${label}: ${left} Prozent übrig`, `${name}, ${label}: ${left} percent left`))}"><i data-css="width:${left}%"></i></span>${window.resetsAt ? `<small>${esc(renews(window.resetsAt))}</small>` : ''}</div>`;
    }).join('');
    return `<div class="st-limit">${harnessLogo(provider.harness)}<div class="st-limit-body"><b>${esc(name)}</b>${until ? `<small class="st-limit-out">${esc(until)}</small>` : ''}${bars || `<small>${t('Meldet keine Angaben', 'Reports no figures')}</small>`}</div></div>`;
  }).join('');
  return section(t('Noch übrig', 'Left over'), card(rows), 'left');
}

/** Loads the numbers again on the open page. Without older numbers to show, a failure offers the retry; `drop`: the shown
 *  numbers belong to another range, so a failure drops them and offers the retry too. */
async function refreshUsage({ drop = false } = {}) {
  try { await loadUsage(); }
  catch (error) { if (drop) cache.usage = null; if (!cache.usage && currentPage === 'usage') loadError = { page: 'usage', message: germanError(error, t('Die Seite konnte nicht geladen werden.', 'The page could not be loaded.')) }; }
  if (currentPage === 'usage' && root?.classList.contains('open')) render();
}

const harnessColor = id => HARNESS_COLOR[id] ? `var(${HARNESS_COLOR[id]})` : 'var(--text-tertiaer)';
/** Figma "Logo" component (24 px in a 28 px box); a program without a logo shows its first letter. */
const harnessLogo = id => `<span class="st-logo">${brandLogo(id, 24) || esc(harnessName(id).charAt(0))}</span>`;
const range = days => {
  const first = days[0], last = days[days.length - 1];
  const day = value => lang === 'en' ? String(value.getDate()) : `${value.getDate()}.`;
  const month = value => lang === 'en' ? value.toLocaleDateString(locale, { month: 'short' }) : value.toLocaleDateString(locale, { month: 'short' }).replace(/\.?$/, '.').replace('Mai.', 'Mai');
  return first.getMonth() === last.getMonth() ? `${day(first)} – ${day(last)} ${month(last)}` : `${day(first)} ${month(first)} – ${day(last)} ${month(last)}`;
};

/** Round chart maximum: 2 ticks of a 1/2/2.5/5 × 10^n step. */
function niceMax(value) {
  if (value <= 0) return 1;
  const half = value / 2;
  const power = 10 ** Math.floor(Math.log10(half));
  const step = [1, 2, 2.5, 5, 10].map(f => f * power).find(f => f >= half);
  return step * 2;
}

const byOrder = (a, b) => (HARNESS_ORDER.indexOf(a) + 1 || 99) - (HARNESS_ORDER.indexOf(b) + 1 || 99);
/** A quiet summary of a long chat (`compact`) costs, but it is no task. */
const tasksOf = rows => rows.filter(run => run.status !== 'compact');
const costOf = rows => rows.some(run => run.costUsd != null) ? rows.reduce((total, run) => total + (run.costUsd || 0), 0) : null;
const listed = names => new Intl.ListFormat(locale, { type: 'conjunction' }).format(names);

/** Costs per day: one bar per day, stacked in the colour of each program that reports costs. */
function renderChart(days, runs) {
  const harnesses = [...new Set(runs.filter(run => run.costUsd).map(run => run.harness))].sort(byOrder);
  const columns = days.map(day => {
    const end = dayFrom(day, 1).getTime();
    const inDay = runs.filter(run => run.startedAt >= day.getTime() && run.startedAt < end);
    return { day, parts: harnesses.map(id => [id, inDay.filter(run => run.harness === id).reduce((sum, run) => sum + (run.costUsd || 0), 0)]) };
  });
  const top = niceMax(Math.max(0, ...columns.map(column => column.parts.reduce((sum, [, v]) => sum + v, 0))));
  const label = v => `${new Intl.NumberFormat(locale, { minimumFractionDigits: 2, maximumFractionDigits: 2 }).format(v)} $`;
  const week = days.length === 7;
  const shown = index => week || [0, 4, 9, 14, 19, 24, days.length - 1].includes(index);
  const dayLabel = (day, index) => !shown(index) ? '' : week ? day.toLocaleDateString(locale, { weekday: 'short' }).replace('.', '') : String(day.getDate());
  const bars = columns.map(({ day, parts }) => {
    const total = parts.reduce((sum, [, v]) => sum + v, 0);
    const title = `${day.toLocaleDateString(locale, { weekday: 'short', day: 'numeric', month: 'short' })}: ${parts.filter(([, v]) => v).map(([id, v]) => `${harnessName(id)} ${money(v)}`).join(', ') || t('keine Kosten', 'no costs')}`;
    const segments = parts.slice().reverse().filter(([, v]) => v > 0).map(([id, v]) => {
      const height = Math.max(2, Math.round(v / top * 130 - 1));
      return `<i data-css="height:${height}px;--c:${harnessColor(id)}" class="${height < 6 ? 'thin' : ''}"></i>`;
    }).join('');
    return `<span class="st-pillar" title="${esc(title)}" aria-label="${esc(title)}" data-total="${total}">${segments}</span>`;
  }).join('');
  const axis = [[top, 0], [top / 2, 65], [0, 130]].map(([v, y]) => `<span class="st-axis" data-css="top:${y - 8}px">${esc(label(v))}</span><span class="st-know" data-css="top:${y}px"></span>`).join('');
  return `<div class="st-chart" data-css="--n:${days.length};--b:${week ? 30 : 10}px" role="img" aria-label="${t('Kosten pro Tag', 'Cost per day')}">${axis}<div class="st-pillars">${bars}</div><div class="st-days">${days.map((day, index) => `<span>${esc(dayLabel(day, index))}</span>`).join('')}</div></div>`
    + (harnesses.length > 1 ? `<div class="st-legend">${harnesses.map(id => `<span><i data-css="--c:${harnessColor(id)}"></i>${esc(harnessName(id))}</span>`).join('')}</div>` : '');
}

/**
 * Nutzung: ONE measure, the costs (maintainer, 2026-12-16: "Textmenge und Kosten zeigen das Gleiche"). The total of the
 * period with its number of tasks, costs per day, then per Orbi and per program. A program that reports no costs (Codex
 * reports only text volume, others only count runs) is named, so its tasks never look free.
 */
function renderUsage() {
  const usage = cache.usage;
  if (!usage) return `<p class="st-load" role="status">${loadingRing()}${t('Nutzung wird geladen …', 'Loading usage …')}</p>`;
  const days = usageDays();
  const runs = usage.runs || [];
  const cost = costOf(runs);
  // A program named as "meldet keine Kosten" reports none at all (Codex). A program that does report them can still have a
  // task without a cost (stopped early, failed): those are only counted, without blaming the program.
  const priced = new Set(runs.filter(run => run.costUsd != null).map(run => run.harness));
  const unpriced = [...new Set(runs.filter(run => !priced.has(run.harness)).map(run => run.harness))].sort(byOrder).map(harnessName);
  const missing = tasksOf(runs).filter(run => run.costUsd == null && priced.has(run.harness)).length;
  const notes = !runs.length ? [t('In diesem Zeitraum hat kein Orbi gearbeitet.', 'No Orbi worked in this period.')] : [
    // The programs work the amount out at API prices, also for a subscription login (Claude Pro or Max), where nothing of it
    // is charged per task: say it is an estimate, so nobody takes it for a bill.
    cost != null ? t('Geschätzte Beträge in US-Dollar, so wie die Programme sie melden. Mit einem Abo sind das nur Richtwerte, bezahlt wird das Abo.', 'Estimated amounts in US dollars, as the programs report them. With a subscription they are only a guide; you pay the subscription.') : '',
    // Both kinds of counted-only tasks are one sentence, so "nur gezählt" is said once.
    unpriced.length ? t(`${listed(unpriced)} ${unpriced.length === 1 ? 'meldet' : 'melden'} keine Kosten, diese Aufgaben sind nur gezählt${missing ? `, ebenso ${missing === 1 ? 'eine weitere' : `${number(missing)} weitere`} ohne Kostenangabe` : ''}.`,
      `${listed(unpriced)} ${unpriced.length === 1 ? 'reports' : 'report'} no costs, so those tasks are only counted${missing ? `, as ${missing === 1 ? 'is one more' : `are ${number(missing)} more`} without a reported cost` : ''}.`) : '',
    missing && !unpriced.length ? t(missing === 1 ? 'Eine Aufgabe ohne Kostenangabe ist nur gezählt.' : `${number(missing)} Aufgaben ohne Kostenangabe sind nur gezählt.`, missing === 1 ? 'One task without a reported cost is only counted.' : `${number(missing)} tasks without a reported cost are only counted.`) : '',
  ].filter(Boolean);
  const overview = `<div class="card st-usage"><div class="st-usage-header">${choice('usageRange', [['week', t('Woche', 'Week')], ['month', t('Monat', 'Month')]], usageRange, t('Zeitraum', 'Period'))}<span>${esc(range(days))}</span></div>
    <div class="st-numbers"><div data-metric="cost"><small>${t('Geschätzte Kosten', 'Estimated cost')}</small><b>${money(cost)}</b></div><div data-metric="tasks"><small>${t('Aufgaben', 'Tasks')}</small><b>${number(tasksOf(runs).length)}</b></div></div>
    ${cost ? renderChart(days, runs) : ''}
    <p class="st-hint-text">${esc(notes.join(' '))}</p></div>`;
  // How much of it all went to whom: by cost, or by tasks while no program reports a cost.
  sharesAt ??= Date.now();
  const share = (part, all, bot) => all > 0 ? `<span class="st-share" aria-hidden="true"><i data-css="--w:${Math.max(2, Math.round(part / all * 100))}%;--age:${Date.now() - sharesAt}ms;--c:${tintOf(bot)}"></i></span>` : '';
  const perOrbi = bots().map(bot => ({ bot, own: runs.filter(run => run.botId === bot.id) })).filter(({ own }) => own.length)
    .map(({ bot, own }) => ({ bot, own, cost: costOf(own) })).sort((a, b) => (b.cost ?? -1) - (a.cost ?? -1) || tasksOf(b.own).length - tasksOf(a.own).length)
    .map(({ bot, own, cost: ownCost }) => listRow({ lead: orbOf(bot, 30), title: bot.name, text: tasks(tasksOf(own).length), under: share(cost ? ownCost || 0 : tasksOf(own).length, cost || tasksOf(runs).length, bot), end: ownCost == null ? '' : value(money(ownCost), true) })).join('');
  const providers = (usage.providers || []).slice().sort((a, b) => byOrder(a.harness, b.harness));
  const perProgram = providers.map(provider => {
    const limit = provider.limit && !provider.limit.error ? ` · ${t('Limit', 'Limit')} ${number(provider.limit.used)} / ${number(provider.limit.total)}${provider.limit.resetAt ? t(`, zurück am ${date(provider.limit.resetAt)}`, `, resets on ${date(provider.limit.resetAt)}`) : ''}` : '';
    return listRow({ lead: harnessLogo(provider.harness), title: harnessName(provider.harness), text: `${tasks(provider.runs)}${provider.runs && provider.costUsd == null ? ` · ${t('meldet keine Kosten', 'reports no costs')}` : ''}${limit}`, end: provider.costUsd == null ? '' : value(money(provider.costUsd), true) });
  }).join('');
  return renderLimits() + section(t('Übersicht', 'Overview'), overview, 'usage')
    + (perOrbi ? section(t('Pro Orbi', 'Per Orbi'), card(perOrbi), 'orbis') : '')
    + section(t('Pro Programm', 'Per program'), card(perProgram || listRow({ title: t('Noch keine Programme', 'No programs yet'), text: t('Melde dich unter „Programme“ bei einem Programm an.', 'Sign in to a program under “Programs”.') })), 'limits');
}

// ---------------------------------------------------------------- Arbeitsumgebung (Figma 05.10)

/** The first state says what this server can do: the navigation and an open page that depends on it follow. */
function showAbilities() {
  const entry = root?.querySelector('[data-page="workspace"]');
  if (!entry) return;
  entry.title = pageName('workspace');
  entry.innerHTML = `${svg(pageIcon('workspace', hasNative() ? 'desktop' : 'mic'), 16)}<span>${esc(entry.title)}</span>`;
  if (root.classList.contains('open') && ['general', 'workspace', 'dictation', 'security'].includes(currentPage) && !content.contains(document.activeElement)) render();
}

function renderWorkspace() {
  const state = store.get().serverState || {};
  const allowed = text => `<span class="st-allowed">${svg('check', 16)}${text}</span>`;
  const permission = (kind, title, text, icon) => listRow({
    icon, title, text, end: cache.permissions?.[kind] === true ? allowed(t('Erlaubt', 'Allowed'))
      : permissionsFresh ? button(t('Erlauben', 'Allow'), `data-permission="${kind}"`)
        : `<span class="st-value small">${loadingText(t('Wird geprüft …', 'Checking …'))}</span>`,
  });
  const inSystemSettings = (kind, title, text, icon) => listRow({ icon, title, text, end: button(t('Systemeinstellungen öffnen', 'Open System Settings'), `data-permission="${kind}"`, 'small') });
  // No yes or no (a Mac app before this check, or no protected file to try): only System Settings knows.
  const fullDisk = !permissionsFresh || typeof cache.permissions?.fullDisk === 'boolean'
    ? permission('fullDisk', t('Festplattenvollzugriff', 'Full Disk Access'), t('Damit Orbis deine Dateien lesen können, auch den Brain-Ordner.', 'So Orbis can read your files, including the brain folder.'), 'folder')
    : inSystemSettings('fullDisk', t('Festplattenvollzugriff', 'Full Disk Access'), t('Den aktuellen Status zeigt macOS in den Systemeinstellungen.', 'macOS shows the current status in System Settings.'), 'folder');
  // Per app, and macOS only tells for running ones: without a clear yes there is nothing to call refused.
  const automationText = t('Damit Orbis andere Apps steuern können. macOS fragt je App.', 'So Orbis can control other apps. macOS asks for each app.');
  // A Mac app that says nothing about automation gets no row for it.
  const automation = !('automation' in (cache.permissions || {})) ? '' : cache.permissions.automation !== true
    ? inSystemSettings('automation', t('Automation', 'Automation'), automationText, 'desktop')
    : permission('automation', t('Automation', 'Automation'), automationText, 'desktop');
  const native = hasNative() ? section(t('Mac-Freigaben', 'Mac permissions'), card(
    permission('screen', t('Bildschirmaufnahme', 'Screen recording'), can('liveScreen') ? t('Für Screenshots und Live-Bildschirm.', 'For screenshots and the live screen.') : t('Damit Orbis in deinen Apps sehen, was sie tun.', 'So Orbis can see what they do in your apps.'), 'image')
    + permission('input', t('Bedienungshilfen', 'Accessibility'), t('Damit Orbis klicken und tippen können.', 'So Orbis can click and type.'), 'desktop')
    + (can('speech') || cache.dictation?.supported ? permission('microphone', t('Mikrofon', 'Microphone'), t('Für Diktieren im Chat.', 'For dictation in chat.'), 'mic') : '')
    + permission('notifications', t('Benachrichtigungen', 'Notifications'), t('Für Hinweise vom Mac.', 'For Mac notifications.'), 'bell')
    + fullDisk
    + automation
    + `<button type="button" class="st-row" data-action="open-mac-plugins">${svg('plug', 16)}<span class="st-text"><b>${t('App-Rechte', 'App permissions')}</b><small>${t('Kalender, Kontakte und mehr findest du unter Plugins.', 'Calendar, contacts and more are under Plugins.')}</small></span>${svg('chevr', 16)}</button>`,
  ), 'mac-access') : '';
  return native + (onThisMac() ? thisMacSection() : '') + (hasNative() ? '' : dictationSection(state));
}

/** Dictation on the server or on this Mac; with both, a choice. */
function dictationSection(state) {
  const server = can('speech'), mac = cache.dictation?.supported ? cache.dictation : null;
  const macChosen = dictationChoice() === 'mac'; // also where no Mac answers: the way back to the server stays
  if (!server && !mac) return '';
  const allowed = text => `<span class="st-allowed">${svg('check', 16)}${text}</span>`;
  const chosen = !server ? 'mac' : macChosen ? 'mac' : !mac ? 'server' : dictationChoice() || (state.speech || mac.state !== 'ready' ? 'server' : 'mac');
  const choiceRow = server && (mac || macChosen) ? listRow({ title: t('Spracherkennung', 'Speech recognition'), end: choice('dictation', [['server', t('Auf dem Server', 'On the server')], ['mac', t('Auf diesem Mac', 'On this Mac')]], chosen, t('Spracherkennung', 'Speech recognition')) }) : '';
  const used = t('Tippe im Chat auf das Mikrofon, um zu diktieren.', 'Use the microphone in chat to dictate.');
  const models = hasModels(mac) ? modelsHtml({ section, card, button }, mac, () => { if (onDictationPage()) render(); }, chosen === 'mac') : '';
  if (chosen === 'mac' && models) return (choiceRow ? section('', card(choiceRow)) : '') + models;
  let row;
  if (chosen === 'server') {
    row = listRow({
      icon: 'mic', title: t('Diktieren', 'Dictation'),
      end: state.speech
        ? allowed(t('Bereit', 'Ready')) + button(t('Entfernen', 'Remove'), `data-action="remove-speech" ${speechBusy ? 'disabled aria-busy="true"' : ''}`, 'small danger quiet')
        : button(speechBusy ? t('Wird installiert …', 'Installing …') : t('Installieren', 'Install'), `data-action="install-speech" ${speechBusy ? 'disabled aria-busy="true"' : ''}`),
      text: state.speech ? used : t('Installiert die Spracherkennung auf deinem Server. Das kann einige Minuten dauern.', 'Installs speech recognition on your server. This can take a few minutes.'),
    });
  } else if (!mac) {
    row = listRow({ icon: 'mic', title: t('Diktieren', 'Dictation'), text: t('Hier geht das nicht. Wähle den Server, um hier zu diktieren.', 'This does not work here. Choose the server to dictate here.') });
  } else {
    const busy = mac.state === 'installing';
    row = listRow({
      icon: 'mic', title: t('Diktieren', 'Dictation'),
      end: mac.state === 'ready'
        ? allowed(t('Bereit', 'Ready')) + button(t('Entfernen', 'Remove'), 'data-action="mac-dictation-remove"', 'small danger quiet')
        : button(busy ? t('Wird installiert …', 'Installing …') : t('Installieren', 'Install'), `data-action="mac-dictation-install" ${busy ? 'disabled aria-busy="true"' : ''}`),
      text: mac.state === 'ready' ? used
        : mac.state === 'error' ? mac.error || t('Die Installation hat nicht geklappt.', 'The installation did not work.')
        : busy && typeof mac.progress === 'number' ? t(`Wird geladen: ${number(Math.round(mac.progress <= 1 ? mac.progress * 100 : mac.progress))} %`, `Loading: ${number(Math.round(mac.progress <= 1 ? mac.progress * 100 : mac.progress))} %`)
        : t('Läuft nur auf diesem Mac, nichts verlässt ihn.', 'Runs only on this Mac, nothing leaves it.'),
    });
  }
  // Also with the server in use the models are here to see: "Use" changes to this Mac.
  return section(t('Spracheingabe', 'Voice input'), card(choiceRow + row), 'speech') + models;
}

function browserRow() {
  const state = macBrowser();
  return listRow({ icon: 'globe', title: 'Browser', ...{
    ready: { text: t('Orbis bedienen Websites mit Google Chrome: unsichtbar und mit eigenen Anmeldungen, getrennt von deinem Chrome.', 'Orbis use websites with Google Chrome: in the background and with their own logins, separate from your Chrome.') },
    loading: { text: t('Wird gerade eingerichtet. Danach können Orbis Websites bedienen.', 'Being set up. After that, Orbis can use websites.') },
    chrome: { text: t('Installiere Google Chrome, damit Orbis Websites bedienen können.', 'Install Google Chrome so Orbis can use websites.'),
      end: `<a class="btn small" href="${CHROME_URL}" target="_blank" rel="noopener noreferrer">${t('Google Chrome laden', 'Get Google Chrome')}</a>` },
  }[state] });
}

/** What a server or an own computer for the Orbis has and OrbitBot straight on the Mac does not: only what `can` says is missing. */
function thisMacSection() {
  const missing = [
    can('liveScreen') ? '' : t('Zusehen und Vormachen', 'Live screen, teaching a task'), can('speech') || cache.dictation?.supported ? '' : t('Diktieren', 'dictation'),
    '1Password', can('commandServers') ? '' : t('Plugins mit eigenem Programm', 'plugins with a program of their own'),
  ].filter(Boolean).join(', ');
  return section(t('Direkt auf diesem Mac', 'Directly on this Mac'), card(
    listRow({ icon: 'desktop', title: t('Das geht hier nicht', 'Not available here'), text: `${missing}.` })
    + browserRow()
    + (paysSelf() ? listRow({ icon: 'card', title: t('Bezahlen', 'Paying'), text: t('Du bezahlst jeden Kauf selbst in deinem Browser.', 'You pay for every purchase yourself in your browser.') }) : ''),
  ), 'this-mac');
}

// ---------------------------------------------------------------- Skills: its own settings page, also found by search (the editor dialog is skills.js)

/** Which picture fits a skill, by the words of its name, else of its description; nothing fits: its first letter. */
const SKILL_ICONS = [
  [/reise|zug|bahn|flug|hotel|urlaub|travel|trip|flight/i, 'suitcase'], [/rechnung|beleg|steuer|zahlung|invoice|receipt|tax/i, 'wallet'],
  [/lern|schul|klausur|vokabel|karteikarte|study|learn|flashcard/i, 'book'], [/einkauf|bestell|shopping|order/i, 'cart'],
  [/woche|termin|kalender|plan|week|calendar|schedule/i, 'calendar'], [/mail|post|brief|inbox/i, 'mail'], [/nachricht|chat|message/i, 'message'],
  [/bild|foto|image|photo/i, 'image'], [/code|programm|github|bug/i, 'code'], [/statistik|auswert|zahlen|chart|report/i, 'chart'],
  [/such|recherch|search|research/i, 'search'], [/dokument|bericht|protokoll|text|notiz|note|summary|zusammenfass/i, 'fileText'],
];
const skillIcon = text => SKILL_ICONS.find(([pattern]) => pattern.test(text))?.[1];
const TONES = ['blau', 'gruen', 'sand', 'violett', 'rosa'];

function renderSkills() {
  if (!cache.skills) return `<p class="st-load" role="status">${loadingRing()}${t('Skills werden geladen …', 'Loading skills …')}</p>`;
  if (!cache.skills.length) {
    return section('', `<div class="card st-empty"><span class="st-empty-icon" aria-hidden="true">${svg('sparkle', 28)}</span><b>${t('Noch keine Skills', 'No skills yet')}</b><small>${t('Mit „Skill hinzufügen“ schreibst du eine Anleitung, die alle Orbis nutzen können.', 'With “Add skill” you write instructions that all Orbis can use.')}</small>${button(t('Skill hinzufügen', 'Add skill'), 'data-action="skill-add"', 'primary')}</div>`, 'skills');
  }
  const tiles = cache.skills.map((skill, index) => {
    const title = skillTitle(skill);
    const icon = skillIcon(`${title} ${skill.name}`) || skillIcon(skill.description || '');
    return `<button type="button" class="st-skill" data-skill="${esc(skill.name)}"><span class="st-skill-icon" data-css="--tone:var(--avatar-${TONES[index % TONES.length]})" aria-hidden="true">${icon ? svg(icon, 20) : esc([...title][0] || '?')}</span><span class="st-text"><b>${esc(title)}</b>${skill.description ? `<small>${esc(skill.description)}</small>` : ''}</span></button>`;
  }).join('');
  return section('', `<div class="st-skills">${tiles}</div>`, 'skills');
}

// ---------------------------------------------------------------- Sicherheit (Figma 05.11)

/** What an exception can cover with one click: the reasons a card can have, in the words of the approval cards. Money is not
 *  among them, it asks anyway; "dauerhaft" is the reason of the rules for one app and says nothing on its own. */
const EXCEPTIONS = [
  ['nachricht', 'send', t('Nachrichten senden', 'Send messages')], ['veroeffentlichen', 'globe', t('Veröffentlichen', 'Publish')],
  ['loeschen', 'trash', t('Endgültig löschen', 'Delete for good')], ['geheimnis', 'key', t('Zugangsdaten nutzen', 'Use login details')],
  ['system', 'gear', t('Konto oder System ändern', 'Change account or system')], ['kalender', 'calendar', t('Kalender lesen', 'Read calendar')],
  ['privat', 'shield', t('Private Daten lesen', 'Read private data')],
];
const wholeReason = (rule, reason) => rule.mode === 'ask' && rule.reason === reason && !rule.contains && !rule.botId;

const REASON_HINTS = {
  nachricht: t('Mails, Nachrichten und Einladungen in deinem Namen', 'Mails, messages and invitations in your name'),
  veroeffentlichen: t('Posts, Seiten und Dateien für andere sichtbar machen', 'Making posts, pages and files visible to others'),
  loeschen: t('Was sich nicht zurückholen lässt', 'What cannot be brought back'),
  geheimnis: t('Passwörter und Karten aus dem Tresor', 'Passwords and cards from the vault'),
  system: t('Einstellungen von Konten, Geräten oder dem Server', 'Settings of accounts, devices or the server'),
  kalender: t('Termine lesen', 'Reading events'),
  privat: t('Nachrichten, Fotos und Dateien auf dem Mac', 'Messages, photos and files on the Mac'),
};
/** A bot's mode is its own only when the user chose it; a server before this flag: own when it differs from the standard. */
const ownsMode = bot => typeof bot.approvalModeOwn === 'boolean' ? bot.approvalModeOwn : approvalMode(bot.approvalMode).id !== approvalMode(currentSettings.approvalMode).id;

const openSections = new Set(); // what is unfolded on the approvals page: 'add', 'apps', 'allowed', 'limits'
const ownPicked = new Set(); // Orbis just picked for an own rule: they keep their row until a mode is chosen
/** A line of a card that unfolds `inside` below it, in the same card. */
const fold = (name, icon, title, value, inside) => `<div class="st-fold" data-anchor="${name}"><button type="button" class="st-row st-unfold" id="sec-${name}" data-action="sec-toggle" data-section="${name}" aria-expanded="${openSections.has(name)}">${svg(icon, 16)}<span class="st-text"><b>${esc(title)}</b></span><span class="st-value">${esc(value)}</span>${svg('chevr', 16)}</button>${openSections.has(name) ? `<div class="st-fold-body">${inside}</div>` : ''}</div>`;

/** The three modes side by side. A choice holds at once for every Orbi without a rule of its own, so the arrow keys, Home and End only
 *  move along: a click, Space or Enter chooses (unlike core/radio-button-group.js, where the arrows choose). */
const modeTiles = (current, name) => `<div class="st-modes" role="radiogroup" aria-label="${esc(name)}" aria-describedby="modeLine">${APPROVAL_MODES.map(mode => `<button type="button" class="st-mode" role="radio" data-mode="${mode.id}" aria-checked="${mode.id === current}" tabindex="${mode.id === current ? 0 : -1}">
    ${svg(mode.icon, 20)}<b>${esc(mode.label)}</b><small>${esc(mode.line)}</small></button>`).join('')}</div>`;

function modeSections() {
  const standard = approvalMode(switches.wanted('setting.approvalMode') || currentSettings.approvalMode);
  const line = {
    ask: t('Deine Orbis fragen vor jedem riskanten Schritt.', 'Your Orbis ask before every risky step.'),
    auto: t('Deine Orbis prüfen selbst und fragen nur, wenn es heikel ist. Bei Geld fragen sie immer.', 'Your Orbis check for themselves and ask only when something is risky. They always ask about money.'),
    all: t('Deine Orbis fragen nur bei Geld, deinen Ausnahmen, Anmeldungen auf fremden Websites und wenn etwas auf deinem Mac bleibend läuft oder nicht prüfbar ist. Was eine Mail oder ein Webhook anstößt, wird genauer geprüft.', 'Your Orbis ask only about money, your exceptions, logins on other websites, and when something would keep running on your Mac or cannot be checked. What a mail or a webhook starts is checked more closely.'),
  }[standard.id];
  const modes = APPROVAL_MODES.map(mode => [mode.id, mode.label]);
  const all = bots(), mine = all.filter(bot => ownsMode(bot) || ownPicked.has(bot.id)), others = all.filter(bot => !mine.includes(bot));
  const rows = mine.map(bot => listRow({
    title: bot.name, lead: orbOf(bot, 32),
    end: dropdownHtml({ id: `approval-${bot.id}`, className: 'st-choice', options: [['standard', t(`Standard (${standard.label})`, `Default (${standard.label})`)], ...modes], value: ownsMode(bot) ? approvalMode(bot.approvalMode).id : 'standard', label: t(`Freigaben von ${bot.name}`, `Approvals of ${bot.name}`) }),
  })).join('');
  const add = others.length ? `<button type="button" class="st-row st-add" id="sec-add" data-action="sec-toggle" data-section="add" aria-expanded="${openSections.has('add')}">${svg('plus', 16)}<span class="st-text"><b>${t('Orbi mit eigener Regel hinzufügen', 'Add an Orbi with its own rule')}</b></span></button>`
    + (openSections.has('add') ? `<div class="st-picks">${others.map(bot => `<button type="button" class="st-pick" data-action="own-add" data-bot="${esc(bot.id)}">${orbOf(bot, 24)}<span>${esc(bot.name)}</span></button>`).join('')}</div>` : '') : '';
  const title = t('Standard für deine Orbis', 'Default for your Orbis');
  return section(title, modeTiles(standard.id, title) + `<p class="st-hint-text" id="modeLine">${esc(line)}</p>`, 'mode')
    + (all.length ? section(mine.length ? t('Deine Orbis mit eigener Regel', 'Your Orbis with their own rule') : '', card(rows + add), 'orbis') : '');
}

function renderSecurity() {
  if (['apps', 'allowed', 'limits'].includes(pendingAnchor)) openSections.add(pendingAnchor); // a search hit unfolds its part
  const { rules } = cache;
  const standard = modeSections();
  if (!rules) return `${standard}<p class="st-load" role="status">${loadingRing()}${t('Ausnahmen werden geladen …', 'Loading exceptions …')}</p>`;
  const ruleRow = rule => {
    const app = toolApp(rule.contains), known = !rule.contains && EXCEPTIONS.find(([reason]) => reason === rule.reason);
    const title = app || rule.contains || known?.[2] || REASONS[rule.reason] || t('Regel', 'Rule');
    return listRow({
      icon: known?.[1] || (rule.mode === 'ask' ? 'plug' : 'check'), lead: brandLogo(app || rule.contains, 16) || '', cls: 'st-rule', title,
      text: [app ? t('Ein Werkzeug dieser App', 'One tool of this app') : '', rule.contains && !app && rule.mode === 'allow' ? REASONS[rule.reason] : '', rule.botId ? t(`Nur ${botName(rule.botId)}`, `Only ${botName(rule.botId)}`) : ''].filter(Boolean).join(' · '),
      end: `<button type="button" class="btn small danger" data-rule-delete="${rule.id}" aria-label="${esc(t(`${title} entfernen`, `Remove ${title}`))}">${svg('trash', 16)}<span>${t('Entfernen', 'Remove')}</span></button>`,
    });
  };
  const asks = rules.filter(rule => rule.mode === 'ask'), allows = rules.filter(rule => rule.mode !== 'ask');
  const switches = EXCEPTIONS.map(([reason, icon, name]) => listRow({ icon, title: name, text: REASON_HINTS[reason], end: toggleSwitch(`except.${reason}`, asks.some(rule => wholeReason(rule, reason)), t(`Zuerst fragen: ${name}`, `Ask first: ${name}`)) })).join('');
  const money = listRow({ icon: 'store', cls: 'st-rule', title: t('Geld ausgeben', 'Spend money'), text: paysSelf() ? t('Du bezahlst jeden Kauf selbst in deinem Browser.', 'You pay for every purchase yourself in your browser.') : t('Nur Routinen mit Kauflimit zahlen selbst.', 'Only routines with a purchase limit pay on their own.'), end: value(t('Immer', 'Always'), true) });
  const label = t('Name der App', 'Name of the app');
  const apps = asks.filter(rule => rule.contains || rule.botId || !EXCEPTIONS.some(([reason]) => reason === rule.reason));
  const exceptions = card(`<div class="st-grid">${money + switches}</div>`)
    + `<p class="st-hint-text">${t('Eingeschaltet fragt jeder Orbi vorher, auch bei „Alles erlauben“.', 'Switched on, every Orbi asks first, even with “Allow everything”.')}</p>`;
  const appRules = `<p class="st-hint-text">${t('Vor jedem Schritt mit dieser App wird gefragt.', 'Every step with this app is asked first.')}</p>`
    + (apps.map(ruleRow).join('')
      + `<form class="st-rule-form" id="settingsRule"><input class="field small" id="settingsRuleContains" maxlength="200" required placeholder="${label}" aria-label="${label}" autocomplete="off"><button class="btn small" type="submit">${t('Hinzufügen', 'Add')}</button></form>`);
  const grants = cache.grants?.map(({ routine, grant, pending }) => listRow({
    title: `${routine.name} · ${botName(routine.botId)}`, text: grantLines(grant, pending).map(line => line.text),
    end: button(t('Widerrufen', 'Revoke'), `data-revoke-grant="${esc(routine.id)}"`, 'small danger'),
  })).join('');
  const none = t('Keine', 'None');
  const appNames = apps.map(rule => toolApp(rule.contains) || rule.contains || botName(rule.botId)).filter(Boolean);
  const limits = paysSelf() && !grants ? '' // no routine can pay where the user pays; a limit from before can still be revoked
    : cache.grants === null ? errorBand(t('Kauflimits konnten nicht geladen werden.', 'Purchase limits could not be loaded.'), 'reload-page')
      : fold('limits', 'wallet', t('Kauflimits für Routinen', 'Routine purchase limits'), cache.grants.length ? number(cache.grants.length) : none,
        grants || `<p class="st-hint-text">${t('Keine Kauflimits eingerichtet', 'No purchase limits set')}</p>`);
  const more = fold('apps', 'plug', t('Bei diesen Apps zuerst fragen', 'Ask first for these apps'), appNames.length > 2 ? number(appNames.length) : appNames.join(', ') || none, appRules)
    + (allows.length ? fold('allowed', 'check', t('Immer erlaubt', 'Always allowed'), number(allows.length), allows.map(ruleRow).join('')) : '');
  return standard + section(t('Zuerst fragen', 'Ask first'), exceptions, 'rules')
    + (cache.grants === null ? section(t('Weitere Regeln', 'More rules'), card(more) + limits) : section(t('Weitere Regeln', 'More rules'), card(more + limits)));
}

/** The Orbi takes its own mode, or goes back to the standard ('standard' is sent as null). It shows at once, is saved behind it,
 *  one save after the other, and a refused one puts the old mode back and says so. */
const botSaves = new Map();
function saveBotMode(id, mode) {
  const apply = patch => store.set({ bots: bots().map(bot => bot.id === id ? { ...bot, ...patch } : bot) });
  const run = async () => {
    const before = bots().find(bot => bot.id === id);
    if (!before) return;
    const shown = { approvalMode: mode === 'standard' ? approvalMode(currentSettings.approvalMode).id : mode, approvalModeOwn: mode !== 'standard' };
    apply(shown);
    try {
      const answer = await ask(`bots/${id}`, 'PATCH', { approvalMode: mode === 'standard' ? null : mode });
      apply({ ...answer, id, ...shown, ...(answer?.approvalMode ? { approvalMode: answer.approvalMode } : {}) });
    } catch (error) {
      apply({ approvalMode: before.approvalMode, approvalModeOwn: before.approvalModeOwn });
      toast(t(`Freigaben nicht geändert. ${germanError(error)}`, `Approvals not changed. ${germanError(error)}`), true);
      if (currentPage === 'security') render();
    }
  };
  const next = (botSaves.get(id) || Promise.resolve()).then(run);
  botSaves.set(id, next);
  return next;
}

function toggleSection(name) {
  if (!openSections.delete(name)) openSections.add(name);
  render();
  content.querySelector(`#sec-${name}`)?.focus({ preventScroll: true });
}
/** The picked Orbi gets its row with the dropdown; nothing changes until a mode is chosen there. */
function pickOwn(id) {
  ownPicked.add(id);
  openSections.delete('add');
  render();
  content.querySelector(`#approval-${CSS.escape(id)} .select__trigger`)?.focus();
}

/** A new exception. The answer is the rule: it shows at once, a slow reload of the whole list cannot hide it for seconds. */
async function addRule(body) {
  const rule = await ask('approval-rules', 'POST', body); // the same rule again comes back as the one it already is
  if (rule?.id != null && Array.isArray(cache.rules)) cache.rules = [...cache.rules.filter(item => item.id !== rule.id), rule];
  return rule;
}
/** The row of a just added exception fades in; a removed one hands the focus on. */
function paintRules(newId, focus) {
  if (currentPage !== 'security') return;
  render();
  if (newId != null && !reducedMotion()) content.querySelector(`[data-rule-delete="${newId}"]`)?.closest('.st-row').animate([{ opacity: 0, transform: 'translateY(-4px)' }, { opacity: 1, transform: 'none' }], { duration: ms(220), easing: curve('orbit-ease-out') });
  content.querySelector(focus)?.focus({ preventScroll: true });
}

let rulesReload = 0;
async function reloadSecurity() {
  const reload = ++rulesReload, rules = await api('approval-rules', 'GET', undefined, true);
  if (reload !== rulesReload) return; // the answer of an earlier change came last: it does not know the newer one
  if (JSON.stringify(rules) === JSON.stringify(cache.rules)) return; // already shown: a repaint could take a button away under a press
  cache.rules = rules;
  if (currentPage === 'security') render();
}

// ---------------------------------------------------------------- Tresor (Composio key and encrypted entries)

/** One entry: its kind's icon (a card's scheme logo), the name, what may be shown of it, Bearbeiten and Löschen. */
function vaultRow(entry) {
  const facts = factsOf(entry);
  const lines = entry.unreadable ? [t('Nicht lesbar', 'Cannot be read')] : vaultSummary(entry.kind, facts);
  const changed = entry.updatedAt ? t(`geändert am ${new Date(entry.updatedAt).toLocaleDateString('de-DE')}`, `changed ${new Date(entry.updatedAt).toLocaleDateString('en-GB')}`) : '';
  // Logins, keys and notes have nothing visible: the row says that a value is kept, never the value.
  if (!lines.length) lines.push([VAULT_MASKED[entry.kind] || '••••••••', changed].filter(Boolean).join(' · '));
  const expired = entry.kind === 'payment_card' && cardExpired(facts?.expiry);
  const lead = entry.kind === 'payment_card' && facts?.brand ? brandLogoHtml({ brand: facts.brand }, { cls: 'blk-logo blk-logo--sm vt-brand', label: true }) : svg(VAULT_ICONS[entry.kind] || 'lock', 16);
  const name = esc(entry.name), id = esc(entry.id);
  const small = lines.map((line, index) => `<small${index === 0 && expired ? ' class="vt-expired"' : ''}>${esc(line)}</small>`).join('');
  return `<div class="st-row vt-row" data-vault-row="${id}" data-vault-kind="${esc(entry.kind)}">${lead}<span class="st-text"><b>${name}</b>${small}</span><span class="st-end">`
    + (entry.unreadable ? '' : `<button type="button" class="ghost" data-vault-edit="${id}" title="${t('Bearbeiten', 'Edit')}" aria-label="${esc(t(`${entry.name} bearbeiten`, `Edit ${entry.name}`))}">${svg('pen', 16)}</button>`)
    + `<button type="button" class="ghost danger" data-vault-delete="${id}" title="${t('Löschen', 'Delete')}" aria-label="${esc(t(`${entry.name} löschen`, `Delete ${entry.name}`))}">${svg('trash', 16)}</button></span></div>`;
}

function renderVault() {
  if (!cache.secrets) return `<p class="st-load" role="status">${loadingRing()}${t('Tresor wird geladen …', 'Loading vault …')}</p>`;
  // The Composio key is set up under Einstellungen → Plugins, not an entry of this list, unless it can only be deleted.
  const entries = cache.secrets.filter(entry => entry.unreadable || String(entry.name).toLowerCase() !== 'composio');
  const lost = entries.filter(entry => entry.unreadable).length;
  const warning = !lost ? '' : errorBand(lost === cache.secrets.length ? VAULT_UNREADABLE : t('Manche Einträge sind beschädigt und nicht mehr lesbar. Lösch sie und trag sie neu ein.', 'Some entries are damaged and can no longer be read. Delete them and enter them again.'));
  // One section per kind, headed by its plural ("Passwörter", "Lieferadressen"), so an address never sits under a heading about logins.
  const kinds = [...Object.keys(VAULT_KINDS), ...new Set(entries.map(entry => entry.kind).filter(kind => !Object.hasOwn(VAULT_KINDS, kind)))];
  const groups = kinds.map(kind => [kind, entries.filter(entry => entry.kind === kind)]).filter(([, list]) => list.length);
  const heading = kind => { const word = VAULT_KIND_WORDS[kind]?.[1] || VAULT_KINDS[kind] || t('Weitere Einträge', 'Other entries'); return `${word.charAt(0).toUpperCase() + word.slice(1)} (${groups.find(([k]) => k === kind)[1].length})`; };
  if (!groups.length) {
    // The empty page offers the five kinds as rows: one press opens the form for that kind.
    const tiles = newVaultKinds().map(kind => `<button type="button" class="st-row vt-kind" data-vault-new="${kind}">${svg(VAULT_ICONS[kind], 16)}<span class="st-text"><b>${esc(VAULT_KINDS[kind])}</b><small>${esc(VAULT_KIND_HINTS[kind])}</small></span><span class="st-end">${svg('chevr', 16)}</span></button>`).join('');
    return section(t('Noch nichts im Tresor. Was möchtest du speichern?', 'Nothing in the vault yet. What do you want to save?'), card(tiles), 'vault');
  }
  return `${warning}<div class="st-groups" data-anchor="vault">${groups.map(([kind, list]) => section(heading(kind), card(list.map(vaultRow).join('')))).join('')}</div>`;
}

// ---------------------------------------------------------------- events

async function nativePreference(key, value) {
  if (!hasNative()) return;
  const command = { openAtLogin: 'set_open_at_login', backgroundWork: 'set_background_work', autoUpdates: 'app_update_auto', macAccess: 'set_mac_access_paused' }[key];
  if (key === 'macAccess') {
    // The Mac app asks natively before it lets the Orbis in again: the switch shows what holds, not what was clicked.
    try { await nativeInvoke(command, { paused: !value }); }
    finally {
      const paused = await nativeInvoke('mac_access_paused').catch(() => null);
      const stopped = typeof paused === 'object' ? paused?.paused : paused;
      if (typeof stopped === 'boolean') cache.native.macAccess = !stopped;
      if (currentPage === 'general') render();
    }
    return;
  }
  await nativeInvoke(command, { enabled: value });
  cache.native[key] = value;
  if (currentPage === 'general') render();
}

/** Notifications were switched on: macOS asks once. After a refusal the page itself leads to the system settings. */
async function askForNotifications() {
  if (!hasNative()) return;
  const now = await nativeInvoke('permission_status').catch(() => null);
  if (now?.notifications === null) await nativeInvoke('request_permission', { kind: 'notifications' }).catch(() => {});
  await loadPermissions();
}

async function saveToggle(key, value) {
  if (key.startsWith('native.')) await nativePreference(key.slice(7), value);
  else if (key === 'notify') {
    await updateSettings({ sound: value, notifications: { enabled: value, direct: value, group: value, routine: value, approval: value } });
    if (value) { chime(); await askForNotifications(); } // only once the switch itself is saved
  } else if (key === 'reduceMotion') await updateSettings({ reduceMotion: value ? 'on' : 'system' });
  else if (key === 'checkin.enabled') {
    // Proactive is also the nightly tidying of memory (the removed entries stay under Wissen).
    cache.checkin = await ask('checkin', 'PUT', { enabled: value });
  } else if (key.startsWith('except.')) await setException(key.slice(7), value);
  else await updateSettings({ [key]: value });
}

/** One of the fixed exceptions is switched: a rule for the whole reason, or all of them gone. */
async function setException(reason, on) {
  if (on) await addRule({ reason, mode: 'ask' });
  else {
    for (const rule of (cache.rules || []).filter(rule => wholeReason(rule, reason))) {
      await ask(`approval-rules/${rule.id}`, 'DELETE');
      cache.rules = cache.rules.filter(item => item.id !== rule.id);
    }
  }
  if (currentPage === 'security') render();
  await reloadSecurity().catch(() => {});
}

let brainBusy = false, brainPicking = false;
async function pickBrain() {
  brainBusy = brainPicking = true; render();
  try {
    const { path } = await api('brain/pick', 'POST', {}, true, 320_000); // the Mac allows five minutes to choose a folder
    if (path) await updateSettings({ brain: path.replace(/\/+$/, '') || path }, t('Second Brain verbunden', 'Second Brain connected'));
  } catch (error) {
    if (currentPage === 'knowledge') pageError = error?.code === 'brain_offline' ? t('Der Mac ist gerade nicht verbunden. Öffne die OrbitBot-App auf dem Mac und versuch es noch einmal.', 'Your Mac is not connected right now. Open the OrbitBot app on the Mac and try again.') : germanError(error);
  } finally { brainBusy = brainPicking = false; if (root?.classList.contains('open')) render(); }
}

async function onClick(event) {
  const move = event.target.closest('[data-mac-move]');
  if (move) {
    if (move.dataset.macMove !== 'delete') setBusy(move);
    try { await macMove(move.dataset.macMove, move.dataset.id); } finally { setBusy(move, false); }
    return;
  }
  const memory = event.target.closest('[data-memory-bot]');
  if (memory) { await openMemory(memory.dataset.memoryBot); return; }
  const revoke = event.target.closest('[data-revoke-grant]');
  if (revoke) {
    const item = cache.grants?.find(({ routine }) => String(routine.id) === revoke.dataset.revokeGrant);
    const ids = (cache.grants || []).map(({ routine }) => String(routine.id)), index = ids.indexOf(revoke.dataset.revokeGrant);
    const neighbour = ids[index + 1] ?? ids[index - 1];
    if (!item || !await revokeGrant(item.routine) || currentPage !== 'security') return;
    await loadPage('security').catch(() => {});
    if (currentPage !== 'security') return;
    // The confirmed button is gone with its row: focus the next limit, else the line that unfolds them.
    const next = neighbour && content.querySelector(`[data-revoke-grant="${CSS.escape(neighbour)}"]`);
    (next || content.querySelector('#sec-limits') || content.querySelector('#sec-apps'))?.focus();
    return;
  }
  const setting = event.target.closest('[data-setting]');
  if (setting) {
    const key = setting.dataset.setting, value = setting.dataset.value;
    // A second click on the chosen colour returns to the default.
    await updateSettings({ [key]: key === 'avatarColor' && currentSettings.avatarColor === value ? null : value });
    return;
  }
  const mode = event.target.closest('.st-mode');
  if (mode) {
    // Like a switch: the last choice counts and is sent after the one on its way. A refused one goes back with the repaint of the error.
    const saving = switches.set('setting.approvalMode', mode.dataset.mode, approvalMode => updateSettings({ approvalMode }));
    render(); // the tiles, the sentence and the rows of the Orbis follow at once
    await saving;
    return;
  }
  const toggleButton = event.target.closest('[data-toggle]');
  if (toggleButton) {
    const value = toggleButton.matches('input[role="switch"]') ? toggleButton.checked : toggleButton.getAttribute('aria-checked') !== 'true';
    const key = toggleButton.dataset.toggle;
    if (key === 'native.macAccess') { // the Mac asks back itself: one question at a time
      // Not `disabled`: that would drop the keyboard focus before the repaint can keep it.
      if (toggleButton.dataset.saving) { event.preventDefault(); return; }
      toggleButton.dataset.saving = 'true';
      try { await saveToggle(key, value); } catch (error) { if (root.classList.contains('open')) render(); throw error; }
      finally { delete toggleButton.dataset.saving; }
      return;
    }
    if (key === 'notify' && value) audioContext(); // still inside the click
    try { await switches.set(key, value, on => saveToggle(key, on)); }
    catch (error) {
      if (root.classList.contains('open')) render();
      toast(t(`Nicht gespeichert. ${germanError(error)}`, `Not saved. ${germanError(error)}`), true);
    }
    return;
  }
  const skill = event.target.closest('[data-skill]');
  if (skill) { await ringWhile(skill.querySelector('.st-skill-icon').firstChild, openSkillEditor(skill.dataset.skill)); return; }
  const action = event.target.closest('[data-action]')?.dataset.action;
  if (action === 'skill-add') { openSkillEditor(); return; }
  if (action === 'reload-page') { openSettings(currentPage); return; }
  if (action === 'save-instructions') {
    const text = content.querySelector('[data-instructions]').value, save = event.target.closest('button');
    setBusy(save);
    savingInstructions = text;
    try { cache.instructions = (await ask('instructions', 'PUT', { text })).text; instructionsElsewhere = false; }
    catch (error) { setBusy(save, false); throw error; }
    finally { savingInstructions = null; }
    if (drafts.get('[data-instructions]') === text) drafts.delete('[data-instructions]'); // text typed meanwhile stays
    toast(t('Gemeinsame Anweisungen gespeichert', 'Shared instructions saved'));
    render();
  } else if (action === 'clear-instructions') { // only the field: "Speichern" makes it count, like any other edit
    const area = content.querySelector('[data-instructions]');
    area.value = '';
    area.dispatchEvent(new Event('input', { bubbles: true }));
    area.focus();
  } else if (action === 'memory-summary') await createSummary();
  else if (action === 'memory-trash') openMemoryTrash();
  else if (action === 'memory-summary-last') { if (summaryState?.last) openSummaryResult(summaryState.last); }
  else if (action === 'open-vault') openVault();
  else if (action === 'open-providers') openSettings('programs');
  else if (action === 'open-profile') openSettings('profile');
  else if (action === 'open-mac-plugins') openSettings('providers', 'mac');
  else if (action === 'sec-toggle') toggleSection(event.target.closest('[data-action]').dataset.section);
  else if (action === 'own-add') pickOwn(event.target.closest('[data-action]').dataset.bot);
  else if (action?.startsWith('dictation-')) await dictationAction(action, event.target.closest('[data-action]').dataset.model, { reload: loadDictation, chooseMac: () => updateSettings({ dictationOn: 'mac' }, null) });
  else if (action === 'mac-dictation-install') {
    // While the server dictates, setting Apple up changes nothing yet: macOS may still refuse. "Use" changes over.
    const serverDictates = can('speech') && store.get().serverState?.speech && dictationChoice() !== 'mac';
    await nativeInvoke('dictation_install');
    if (!serverDictates) await updateSettings({ dictationOn: 'mac' }, null);
    await loadDictation();
  }
  else if (action === 'mac-dictation-remove') {
    const words = hasModels(cache.dictation) ? appleOffWords() // among the models it is only one of them
      : { title: t('Diktieren entfernen?', 'Remove dictation?'), text: t('Du kannst Diktieren hier wieder installieren.', 'You can reinstall dictation here.'), confirm: t('Entfernen', 'Remove') };
    if (!await confirmDialog({ run: () => nativeInvoke('dictation_remove'), ...words, danger: true })) return;
    await loadDictation();
  }
  else if (action === 'whats-new') openWhatsNew();
  else if (action === 'update-open') await openUpdate();
  else if (action === 'update-look') { lookedAt = 0; if (await lookForUpdate()) { lookedAt = Date.now(); if (currentPage === 'general') render(); } }
  else if (action === 'copy-server') copyButton(event.target.closest('[data-action]'), await copyText(location.origin));
  else if (action === 'brain-pick') await pickBrain();
  else if (action === 'brain-view') openBrainNotes();
  else if (action === 'brain-clear') {
    brainBusy = true; render();
    try { await updateSettings({ brain: null }, t('Second Brain getrennt', 'Second Brain disconnected')); } finally { brainBusy = false; if (root?.classList.contains('open')) render(); }
  }
  else if (action === 'install-speech') await installSpeech();
  else if (action === 'remove-speech') {
    const dropSpeech = async () => {
      speechBusy = true;
      render();
      try {
        await ask('speech/install', 'DELETE').catch(speechFailed(t('Das Entfernen hat nicht geklappt. Versuch es gleich noch einmal.', 'Removing it did not work. Try again in a moment.')));
        store.set({ serverState: { ...store.get().serverState, speech: false } });
      } finally {
        speechBusy = false;
        if (onDictationPage()) render();
      }
    };
    if (!await confirmDialog({ run: dropSpeech, title: t('Diktieren entfernen?', 'Remove dictation?'), text: t('Du kannst Diktieren hier wieder installieren.', 'You can reinstall dictation here.'), confirm: t('Entfernen', 'Remove'), danger: true })) return;
  }
  else if (action === 'reset-settings') {
    const reset = () => {
      clearTimeout(runTimer);
      runDraft = null;
      return updateSettings({ maxConcurrentRuns: null, language: 'system', replyLength: 'medium', theme: 'dark', accent: DEFAULT_ACCENT, avatarColor: null, avatarFont: null, reduceMotion: 'system', sound: true, notifications: { enabled: true, direct: true, group: true, routine: true, approval: true } }, t('Einstellungen zurückgesetzt', 'Settings reset'));
    };
    await confirmDialog({ run: reset, title: t('Einstellungen zurücksetzen?', 'Reset settings?'), text: RESET_TEXT, confirm: t('Zurücksetzen', 'Reset'), danger: true });
  }
  else if (action === 'run-retry') {
    const loading = loadRuns(() => currentPage === 'general');
    paintRuns(); // the ring while it asks
    await loading;
  }
  else if (action === 'run-recommended') {
    const value = cache.runLimit.recommended;
    runStepper?.setValue(value);
    chooseRuns(value);
    runStepper?.input.focus({ preventScroll: true });
  }
  else if (action === 'change-server') {
    await changeServer();
  }
  const remove = event.target.closest('[data-rule-delete]');
  if (remove) { // no question: typing the app's name again brings it back
    if (remove.disabled) return;
    setBusy(remove);
    const id = remove.dataset.ruleDelete;
    const rows = [...content.querySelectorAll('[data-rule-delete]')], next = rows[rows.indexOf(remove) + 1] || rows[rows.indexOf(remove) - 1];
    try {
      await ask(`approval-rules/${id}`, 'DELETE');
      cache.rules = (cache.rules || []).filter(rule => String(rule.id) !== id);
      paintRules(null, next ? `[data-rule-delete="${next.dataset.ruleDelete}"]` : content.querySelector('#settingsRuleContains') ? '#settingsRuleContains' : '#sec-apps');
      await reloadSecurity().catch(() => {});
    } finally { setBusy(remove, false); }
    return;
  }
  const vaultNew = event.target.closest('[data-vault-new]');
  if (vaultNew) { openVault(null, vaultNew.dataset.vaultNew); return; }
  const vaultEdit = event.target.closest('[data-vault-edit]');
  if (vaultEdit) { const entry = (cache.secrets || []).find(item => item.id === vaultEdit.dataset.vaultEdit); if (entry) openVault(entry); return; }
  const vaultDelete = event.target.closest('[data-vault-delete]');
  if (vaultDelete) { await deleteVaultEntry(vaultDelete); return; }
  const permission = event.target.closest('[data-permission]');
  if (permission) {
    const kind = permission.dataset.permission;
    // Full Disk Access has no macOS prompt, only its list in System Settings.
    const result = kind === 'fullDisk' || (kind === 'notifications' && cache.permissions?.notifications === false)
      ? { granted: false } : await nativeInvoke('request_permission', { kind });
    // "full-disk" is the name every Mac app version knows.
    if (!result?.granted && !result?.asked) await nativeInvoke('open_permission_settings', { kind: kind === 'fullDisk' ? 'full-disk' : kind });
    await loadPermissions();
  }
}

async function saveField(input, leaving = false) {
  if (input.id === 'settingsLanguage') {
    try { await updateSettings({ language: input.value }); }
    catch (error) { input.value = languageChoice(); throw error; }
    return;
  }
  if (input.id.startsWith('approval-')) {
    const id = input.id.slice(9);
    if (input.value === 'standard') ownPicked.delete(id);
    await saveBotMode(id, input.value);
    if (bots().some(bot => bot.id === id && ownsMode(bot))) ownPicked.delete(id); // the rule keeps the row now; a refused one leaves it picked
    render();
    return;
  }
  if (input.id === 'setting-dictation') {
    await switches.set('setting.dictation', input.value, dictationOn => updateSettings({ dictationOn }));
    window.dispatchEvent(new CustomEvent('orbit:dictation'));
    return;
  }
  if (input.matches('.st-choice')) {
    const key = input.id.replace('setting-', '');
    // The numbers of the other range replace the shown ones when they come.
    if (key === 'usageRange') { usageRange = input.value; await refreshUsage({ drop: true }); return; }
    // Like a switch: the last choice counts and is sent after the one on its way. A refused one goes back with the repaint of the error.
    await switches.set(`setting.${key}`, input.value, wish => updateSettings({ [key]: wish }));
    return;
  }
  if (input.matches('[data-input-setting]')) {
    const key = input.dataset.inputSetting, selector = `[data-input-setting="${key}"]`;
    const value = input.value.trim(), sequence = loadSequence;
    if (leaving && (!drafts.has(selector) || savingFields.get(selector) === value)) return; // nothing typed, or its change is on the way already
    // The server refuses an empty name (400): an emptied field goes back to the saved name instead of failing.
    if (key === 'name' && !value) { drafts.delete(selector); input.value = currentSettings.name || ''; toast(t('Dein Name darf nicht leer sein. Der alte Name bleibt.', 'Your name cannot be empty. The old name stays.'), true); return; }
    const done = () => { if (drafts.get(selector)?.trim() === value) drafts.delete(selector); }; // text typed meanwhile stays
    if (value === String(currentSettings[key] || '')) { done(); return; }
    savingFields.set(selector, value);
    try {
      await updateSettings({ [key]: value }, key === 'name' ? t('Name gespeichert', 'Name saved') : '');
      done();
    } catch (error) {
      // On another page by now: its band would never say so. The text stays in the field.
      if (sequence === loadSequence && root?.classList.contains('open')) throw error;
      toast(key === 'name' ? t('Dein Name wurde nicht gespeichert.', 'Your name was not saved.') : t('Dein Beruf wurde nicht gespeichert.', 'Your occupation was not saved.'), true);
    } finally { if (savingFields.get(selector) === value) savingFields.delete(selector); }
  }
}

function onInput(event) {
  const selector = DRAFT_FIELDS.find(item => event.target.matches(item));
  if (selector === '[data-instructions]' && !drafts.has(selector)) instructionsElsewhere = false; // a new draft starts from the newest text
  if (selector) drafts.set(selector, event.target.value);
  if (!event.target.matches('[data-instructions]')) return;
  const text = event.target.value;
  if (text === (cache.instructions ?? '')) { drafts.delete('[data-instructions]'); instructionsElsewhere = false; content.querySelector('[data-instructions-elsewhere]')?.remove(); }
  content.querySelector('#settingsInstructionCount').textContent = instructionCount(text);
  content.querySelector('[data-action="save-instructions"]').disabled = text === (cache.instructions ?? '');
  content.querySelector('[data-action="clear-instructions"]').disabled = !text;
}

async function onSubmit(event) {
  event.preventDefault();
  const form = event.target;
  if (form.id === 'settingsRule') {
    const contains = form.querySelector('#settingsRuleContains').value.trim();
    if (!contains) return;
    const submit = form.querySelector('[type="submit"]');
    if (submit.disabled) return;
    setBusy(submit);
    try {
      const rule = await addRule({ reason: 'dauerhaft', mode: 'ask', contains });
      if (drafts.get('#settingsRuleContains')?.trim() === contains) drafts.delete('#settingsRuleContains');
      paintRules(rule?.id, '#settingsRuleContains');
      await reloadSecurity().catch(() => {});
    } finally { setBusy(submit, false); }
  }
}

/** The server's plain "bad request" says nothing here (there is no field to check): say what failed instead. */
const speechFailed = sentence => error => { throw error?.code === 'bad_request' && !plainServerLine(error.message) ? new Error(sentence) : error; };

/** Dictation is installed on the server in the background; check every few seconds until it is there. */
async function installSpeech() {
  speechBusy = true;
  render();
  try {
    const { id } = await ask('speech/install', 'POST', {}).catch(speechFailed(t('Die Installation hat nicht geklappt. Versuch es gleich noch einmal.', 'The installation did not work. Try again in a moment.')));
    let missed = 0;
    for (let attempt = 0; attempt < 240; attempt++) {
      // The server installs on by itself: a short break of the connection (no answer at all) is no failure of it.
      const job = await ask(`logins/${encodeURIComponent(id)}`).catch(error => { if (error.status || ++missed > 12) throw error; return null; });
      if (!job) { await new Promise(resolve => setTimeout(resolve, 5000)); continue; }
      missed = 0;
      if (job.status === 'done') {
        store.set({ serverState: await ask('state') });
        return;
      }
      if (job.status === 'failed') throw new Error(job.error);
      await new Promise(resolve => setTimeout(resolve, 5000));
    }
    throw new Error(t('Diktieren wird noch installiert. Schau später erneut nach.', 'Dictation is still installing. Check again later.'));
  } finally {
    speechBusy = false;
    if (onDictationPage()) render();
  }
}

/** The "Ton" setting: a soft two-note chime (no sound file needed). */
let audio = null;
/** One shared AudioContext, created (and resumed) inside a click so the browser lets it play later. */
function audioContext() {
  try {
    audio ||= new (window.AudioContext || window.webkitAudioContext)();
    if (audio.state === 'suspended') audio.resume().catch(() => {});
  } catch { audio = null; }
  return audio;
}
function chime() {
  try {
    const context = audioContext();
    if (!context) return;
    [[660, 0], [880, .14]].forEach(([frequency, delay]) => {
      const oscillator = context.createOscillator(), gain = context.createGain();
      oscillator.type = 'sine';
      oscillator.frequency.value = frequency;
      gain.gain.setValueAtTime(0, context.currentTime + delay);
      gain.gain.linearRampToValueAtTime(.12, context.currentTime + delay + .02);
      gain.gain.exponentialRampToValueAtTime(.001, context.currentTime + delay + .45);
      oscillator.connect(gain).connect(context.destination);
      oscillator.start(context.currentTime + delay);
      oscillator.stop(context.currentTime + delay + .5);
    });
  } catch {}
}

window.addEventListener('orbit:skills-changed', () => { if (root?.classList.contains('open') && currentPage === 'skills') openSettings('skills'); });
window.addEventListener('orbit:change-server', event => { changeServer(event.detail); });
window.addEventListener('orbit:open-memory', event => openMemory(event.detail.botId));
window.addEventListener('orbit:open-settings', event => {
  event.preventDefault();
  openSettings(event.detail?.page || 'general', event.detail?.anchor || null);
});

/** Only a new Orbi message chimes: not an update of an old one, and not in the chat you are looking at. */
const chimed = new Set();
function chimeFor(message) {
  const group = message?.groupId, id = `${group ? 'group' : 'bot'}:${message?.id}`; // numbered apart
  // An Orbi's words, or a card that waits for an answer; not how a group shares out the work.
  const speaks = group ? message.sender && message.text && !message.kind && !['route', 'member'].includes(message.msgKind) : message?.role === 'bot' && (message.text || waitsForUser(message.card));
  if (!speaks || !currentSettings?.sound || chimed.has(id)) return;
  chimed.add(id);
  if (chimed.size > 500) chimed.delete(chimed.values().next().value);
  if (message.at && Date.now() - message.at > 30000) return;
  const state = store.get();
  const watching = state.currentType === (group ? 'group' : 'bot') && state.current?.id === (group || message.botId) && document.hasFocus() && !document.hidden;
  if (!watching) chime();
}

/** Another window saved the shared instructions. A text typed here stays, but the page says that saving it replaces the other. */
function followInstructions(text, shown) {
  if (cache.instructions === null || text === cache.instructions) return; // not read yet, or known
  const draft = drafts.get('[data-instructions]');
  cache.instructions = text;
  if (draft === text) drafts.delete('[data-instructions]');
  else if (draft !== undefined && text !== savingInstructions) instructionsElsewhere = true;
  if (shown) render();
}

onServerEvent(value => {
  const open = root?.classList.contains('open');
  if (value.type === 'message' || value.type === 'groupMessage') chimeFor(value.message);
  if (value.type === 'instructions') followInstructions(value.text, open && currentPage === 'profile');
  else if (value.type === 'changed') followChange(CHANGED_PAGE[value.area]);
  else if (value.type === 'usage' && open && currentPage === 'usage') refreshUsage();
});

// The Mac's dictation changed (installed, or chosen in another place): the open page follows.
window.addEventListener('orbit:dictation', () => {
  if (onDictationPage()) { if (!listOpen() && !content.contains(document.activeElement)) render(); return; }
  // The window was loaded anew (another language) while a model loads: followed from here too.
  if (dictationBusy(macDictation())) { clearTimeout(dictationTimer); dictationTimer = setTimeout(loadDictation, 5000); }
});
window.addEventListener('orbit:resync', () => followChange(currentPage, true));

/** What another window (or an Orbi) changed shows on the open page: `changed` names the area, never its content. */
const CHANGED_PAGE = { checkin: 'general', rules: 'security', vault: 'vault', skills: 'skills' };
const CHANGED_LIST = { general: ['checkin', 'checkin'], security: ['rules', 'approval-rules'], vault: ['secrets', 'secrets'], skills: ['skills', 'skills'] };
const FOLLOWS = ['general', 'profile', 'security', 'vault', 'skills'];
let followTimer = 0;
function followChange(page, all = false) {
  if (!FOLLOWS.includes(page) || page !== currentPage || !root?.classList.contains('open')) return;
  clearTimeout(followTimer);
  // A moment later: this window's own change has answered by then. Never under an open list or a field being typed in.
  followTimer = setTimeout(async () => {
    if (page !== currentPage || !root.classList.contains('open')) return;
    if (inUse() || runDraft !== null) { followChange(page, all); return; }
    try {
      // This window's own change shows already.
      const [key, path] = all ? [] : CHANGED_LIST[page];
      if (key && JSON.stringify(await api(path, 'GET', undefined, true)) === JSON.stringify(cache[key])) return;
      if (page === currentPage) await (page === 'vault' && !all ? loadVault() : loadPage(page, loadSequence, true));
    } catch {} // a failed reload keeps the page as it was
  }, 400);
}

let ownTimer = 0;
/** An own rule set in another window gets its row here, and one that went back to the standard loses it. Never under an open list. */
function followOwnRules() {
  clearTimeout(ownTimer);
  if (currentPage !== 'security' || !currentSettings || loadError || !root?.classList.contains('open')) return;
  const shown = [...content.querySelectorAll('.cell-select[id^="approval-"]')].map(field => field.id.slice(9));
  const wanted = bots().filter(bot => ownsMode(bot) || ownPicked.has(bot.id)).map(bot => bot.id);
  if (shown.join() === wanted.join()) return;
  if (inUse()) ownTimer = setTimeout(followOwnRules, 400);
  else render();
}

store.subscribe((state, previous) => {
  if (state.appSettings && state.appSettings !== previous.appSettings) adoptSettings(state.appSettings); // a change event or the reload after a lost connection
  if (state.serverState?.speech !== previous.serverState?.speech && onDictationPage()) render();
  if (JSON.stringify([state.serverState?.computer, state.serverState?.can]) !== JSON.stringify([previous.serverState?.computer, previous.serverState?.can])) showAbilities();
  if (state.bots !== previous.bots && currentPage === 'security') {
    for (const bot of state.bots) {
      const field = content?.querySelector(`#${CSS.escape(`approval-${bot.id}`)}`), mode = ownsMode(bot) ? approvalMode(bot.approvalMode).id : 'standard';
      if (field && field.value !== mode) field.value = mode;
    }
    followOwnRules();
  }
  // Wissen, Nutzung and Freigaben list every Orbi: a page restored before the first state (or open while an Orbi comes or goes) follows the list.
  const roster = list => (list || []).map(bot => `${bot.id}:${bot.name}`).join('|'); // not every status change of a working Orbi
  if (roster(state.bots) !== roster(previous.bots) && ['knowledge', 'usage', 'security'].includes(currentPage) && root?.classList.contains('open') && !content.contains(document.activeElement)) render();
});

// ---------------------------------------------------------------- Tresor (OrbitBot only, not in Figma 05)

const VAULT_KINDS = { login: t('Passwort für eine Website', 'Password for a website'), api_key: t('Schlüssel (API-Key)', 'Key (API key)'), payment_card: t('Zahlungskarte', 'Payment card'), note: t('Geheime Notiz', 'Secret note'), address: t('Lieferadresse', 'Delivery address') };
// Short words for running text (one, many); a kind without words falls back to its label, so no kind goes missing.
const VAULT_KIND_WORDS = { login: [t('Passwort', 'Password'), t('Passwörter', 'Passwords')], api_key: [t('Schlüssel', 'key'), t('Schlüssel', 'keys')], payment_card: [t('Zahlungskarte', 'payment card'), t('Karten', 'cards')], note: [t('Notiz', 'note'), t('Notizen', 'notes')], address: [t('Lieferadresse', 'delivery address'), t('Lieferadressen', 'delivery addresses')] };
/** Where the user pays, the server keeps no card data: a new entry does not offer a card there. */
const newVaultKinds = () => Object.keys(VAULT_KINDS).filter(kind => kind !== 'payment_card' || !paysSelf());
const VAULT_ICONS = { login: 'lock', api_key: 'key', payment_card: 'card', note: 'note', address: 'mappin' };
/** The kind choice of the form: one short word each, so all five fit in one row. */
/** What each kind is for: the empty page and the form say it in the same words. */
const VAULT_KIND_HINTS = {
  login: t('Damit sich ein Orbi für dich anmelden kann.', 'So an Orbi can sign in for you.'),
  api_key: t('Für Programme und Dienste, die einen Schlüssel brauchen.', 'For programs and services that need a key.'),
  payment_card: t('Für Käufe, die du im Chat freigibst.', 'For purchases you approve in the chat.'),
  note: t('Zum Beispiel ein WLAN-Passwort oder ein Code.', 'For example a Wi-Fi password or a code.'),
  address: t('Wohin deine Bestellungen geliefert werden.', 'Where your orders are delivered.'),
};
/** What a row says for a kind with nothing visible: that a value is kept, never the value. */
const VAULT_MASKED = { login: t('Passwort ••••••••', 'Password ••••••••'), api_key: t('Schlüssel ••••••••', 'Key ••••••••'), note: t('Notiz ••••••••', 'Note ••••••••') };
const VAULT_NAME_EXAMPLES = { login: t('Schulportal', 'School portal'), api_key: t('Wetterdienst', 'Weather service'), payment_card: t('Meine Kreditkarte', 'My credit card'), note: t('WLAN zu Hause', 'Home Wi-Fi'), address: t('Zuhause', 'Home') };
/** The kinds whose facts the app may read (`form-values`): the row shows them, the edit form fills them in. */
const VAULT_VISIBLE = ['address', 'payment_card'];
/** Facts per entry id: `{ updatedAt, values }`, read again only when the entry changed. */
const vaultFacts = new Map();
/** The facts of the entry as it is now: after a change whose facts could not be read there are none, never the old ones. */
const factsOf = entry => { const facts = vaultFacts.get(entry.id); return facts?.updatedAt === entry.updatedAt ? facts.values : undefined; };

/** The entries, then the visible facts of addresses and cards. A failed fact read only costs that row its summary. */
async function readVault() {
  const secrets = await api('secrets', 'GET', undefined, true);
  // A list that comes late never replaces newer facts.
  const known = entry => vaultFacts.get(entry.id)?.updatedAt >= entry.updatedAt;
  await Promise.all(secrets.filter(entry => VAULT_VISIBLE.includes(entry.kind) && !entry.unreadable && !known(entry)).map(entry =>
    api(`secrets/${encodeURIComponent(entry.id)}/form-values`, 'GET', undefined, true)
      .then(facts => { if (!known(entry)) vaultFacts.set(entry.id, { updatedAt: entry.updatedAt, values: facts.values }); })
      .catch(() => {})));
  return secrets;
}

/** Reloads the entries of the Tresor page. The answer of an earlier reload that comes last is dropped. */
let vaultReload = 0, vaultJob;
const loadVault = () => (vaultJob = reloadVault());
async function reloadVault() {
  const reload = ++vaultReload, secrets = await readVault();
  if (reload !== vaultReload) return vaultJob; // the newer reload paints, the caller waits for it
  cache.secrets = secrets;
  if (!root?.classList.contains('open') || currentPage !== 'vault') return;
  // An entry that was added or deleted shows where: the others glide, it fades.
  const play = content.querySelector('.vt-row') ? watchRows(() => content, '.st-groups > .st-section, .vt-row', el => el.dataset.vaultRow || el.querySelector('.vt-row')?.dataset.vaultKind) : null;
  render();
  play?.();
}

/** Löschen asks first (naming the entry), then moves the focus to the next row, or to "Neuer Eintrag" when none is left. */
async function deleteVaultEntry(trigger) {
  const id = trigger.dataset.vaultDelete;
  const name = (cache.secrets || []).find(item => item.id === id)?.name || '';
  const order = [...content.querySelectorAll('[data-vault-row]')].map(row => row.dataset.vaultRow);
  try {
    if (!await confirmDialog({ run: () => ask(`secrets/${encodeURIComponent(id)}`, 'DELETE'), title: name ? t(`„${name}“ löschen?`, `Delete “${name}”?`) : t('Eintrag löschen?', 'Delete entry?'), text: t('Dieser Eintrag wird endgültig aus dem Tresor gelöscht. Das lässt sich nicht rückgängig machen.', 'This entry will be deleted from the vault for good. This cannot be undone.'), confirm: t('Löschen', 'Delete'), danger: true })) return;
  } catch (error) {
    pageError = t(`„${name}“ wurde nicht gelöscht. ${germanError(error)}`, `“${name}” was not deleted. ${germanError(error)}`);
    await loadVault().catch(() => render()); // an entry that is already gone leaves the list
    return;
  }
  vaultFacts.delete(id);
  toast(t(`„${name}“ gelöscht`, `“${name}” deleted`));
  await loadVault();
  const at = order.indexOf(id);
  const next = [...order.slice(at + 1), ...order.slice(0, at).reverse()].map(other => content.querySelector(`[data-vault-edit="${CSS.escape(other)}"]`)).find(Boolean);
  (next || content.querySelector('[data-action="open-vault"]'))?.focus();
}

/** Marks one field as wrong (red field, the reason under it) or clears it with an empty `message`. */
function vaultFieldMessage(fld, message) {
  if (!fld) return;
  let note = fieldLine(fld);
  if (!note && message) { note = document.createElement('small'); fld.append(note); }
  if (note && !('hint' in note.dataset)) note.dataset.hint = note.textContent;
  fld.classList.toggle('error', !!message);
  if (note) { note.textContent = message || note.dataset.hint; note.hidden = !note.textContent; }
  fld.querySelectorAll('input, textarea, .select__trigger').forEach(input => input.setAttribute('aria-invalid', String(!!message)));
}

/**
 * The form for a new entry (of `startKind`), or for editing `entry`. One dialog (modal) with the kind choice on top
 * (new entries only: an entry keeps its kind), the visible name, then the fields of the kind in their order.
 * An address and a card's holder and expiry are filled in; masked values stay empty and an empty field keeps them.
 */
export function openVault(entry, startKind = 'login') {
  const edit = !!entry?.id;
  let kind = edit ? entry.kind : (VAULT_KIND_FIELDS[startKind] ? startKind : 'login');
  const facts = edit ? factsOf(entry) || null : null;
  const typed = {}; // what was typed per kind and field ("login:password"), kept when the kind changes and back; a key never lands in a note's plain field
  const kindChoice = edit ? '' : `<div class="fld vt-kind-field"><span>${t('Was möchtest du speichern?', 'What do you want to save?')}</span>${dropdownHtml({
    id: 'vaultKind', value: kind, label: t('Was möchtest du speichern?', 'What do you want to save?'),
    options: newVaultKinds().map(key => [key, VAULT_KINDS[key]]),
  })}</div>`;
  modal({
    title: edit ? t(`„${entry.name}“ bearbeiten`, `Edit “${entry.name}”`) : t('Neuer Eintrag', 'New entry'), form: true, className: 'medium', start: '#vaultName',
    body: `${kindChoice}<p class="dialog-hint" id="vaultHint"></p>
      <label class="fld" data-fld="label"><span>${t('Bezeichnung', 'Label')}</span><input class="field" id="vaultName" maxlength="100" autocomplete="off"><small>${t('Mit diesem Namen fragen deine Orbis danach.', 'Your Orbis ask for it by this name.')}</small></label>
      <div class="dialog-fields" id="vaultFields"></div>
      <p class="dialog-error" id="vaultError" role="alert" hidden></p>`,
    foot: `<button type="button" class="btn quiet" data-close>${t('Abbrechen', 'Cancel')}</button><button type="submit" class="btn primary" id="vaultSave">${t('Speichern', 'Save')}</button>`,
    onOpen: (layer, ctl) => {
      layer.id = 'vault';
      const $v = selector => layer.querySelector(selector);
      const hint = () => {
        const kept = edit && !VAULT_VISIBLE.includes(kind) ? ` ${t('Ein leeres Feld lässt den Wert, wie er ist.', 'An empty field keeps the value as it is.')}` : '';
        const masked = edit && kind === 'payment_card' ? ` ${t('Lässt du die Kartennummer leer, bleibt sie erhalten.', 'Leave the card number empty to keep it.')}` : '';
        $v('#vaultHint').textContent = `${VAULT_KIND_HINTS[kind] || ''}${kept}${masked}`;
        $v('#vaultName').placeholder = t(`Zum Beispiel: ${VAULT_NAME_EXAMPLES[kind] || 'Schulportal'}`, `For example: ${VAULT_NAME_EXAMPLES[kind] || 'School portal'}`);
      };
      // One field: its label, the saved value where it may be shown, else empty (a masked value is kept when it stays empty).
      const fieldFor = key => {
        const [, type = 'password', auto] = SECRET_FIELDS[key] || [];
        const shown = facts && Object.hasOwn(facts, key) ? String(facts[key] ?? '') : null;
        if (key === 'country') {
          const saved = typed[`${kind}:country`] ?? shown ?? '';
          const code = countryCode(saved);
          const options = [...COUNTRIES, ...(saved && !code ? [[saved, saved]] : [])];
          const wrapper = document.createElement('div');
          wrapper.className = 'fld';
          wrapper.dataset.fld = 'country';
          wrapper.innerHTML = `<span>${esc(secretLabel('country'))}</span>${dropdownHtml({ id: 'vaultCountry', options, value: code || saved || 'DE', label: secretLabel('country') })}`;
          return wrapper;
        }
        const keep = edit && shown === null; // a masked value: empty keeps it
        const last4 = key === 'number' && facts?.last4 ? `•••• ${facts.last4} · ` : '';
        const placeholder = keep ? `${last4}${t('unverändert', 'unchanged')}` : SECRET_PLACEHOLDERS[key] || '';
        const item = field({ label: secretLabel(key, kind), type: kind === 'note' ? 'text' : type, placeholder, multiline: kind === 'note' });
        item.dataset.fld = key;
        const input = item.querySelector('input, textarea');
        input.dataset.vf = key;
        if (keep) input.dataset.keep = '';
        if (shown !== null) input.dataset.saved = shown;
        input.value = typed[`${kind}:${key}`] ?? shown ?? '';
        input.autocomplete = ['address', 'payment_card'].includes(kind) && auto && key !== 'number' ? auto : 'off';
        if (keep && !(VAULT_REQUIRED[kind] || []).includes(key)) {
          // An empty field keeps the hidden value, so taking it away needs a button of its own.
          const remove = document.createElement('button');
          remove.type = 'button'; remove.className = 'btn small quiet vt-remove'; remove.dataset.vaultRemove = key;
          const show = () => {
            const gone = 'remove' in input.dataset;
            remove.textContent = gone ? t('Doch behalten', 'Keep after all') : t('Entfernen', 'Remove');
            remove.setAttribute('aria-label', `${secretLabel(key, kind).replace(/ \(optional\)$/, '')}: ${remove.textContent}`);
            input.disabled = gone; input.placeholder = gone ? t('Wird beim Speichern entfernt', 'Removed when you save') : placeholder;
          };
          remove.onclick = event => {
            event.preventDefault();
            if ('remove' in input.dataset) delete input.dataset.remove; else { input.dataset.remove = ''; input.value = ''; vaultFieldMessage(item, ''); }
            show();
          };
          item.append(remove); show();
        }
        if (key === 'number') input.inputMode = 'numeric';
        if (key === 'expiry') input.maxLength = 7;
        return item;
      };
      const PAIRS = { zip: 'city' };
      const fields = () => {
        const before = $v('#vaultFields').dataset.kind;
        $v('#vaultFields').querySelectorAll('[data-vf]').forEach(input => { typed[`${before}:${input.dataset.vf}`] = input.value; });
        const country = $v('#vaultCountry');
        if (country) typed[`${before}:country`] = country.value;
        const items = [];
        for (const key of VAULT_KIND_FIELDS[kind] || ['value']) {
          if (Object.values(PAIRS).includes(key)) continue;
          if (!PAIRS[key]) { items.push(fieldFor(key)); continue; }
          const pair = document.createElement('div');
          pair.className = `vt-pair vt-pair-${key}`;
          pair.append(fieldFor(key), fieldFor(PAIRS[key]));
          items.push(pair);
        }
        $v('#vaultFields').replaceChildren(...items);
        $v('#vaultFields').dataset.kind = kind;
        $v('#vaultError').hidden = true;
        vaultFieldMessage($v('[data-fld="label"]'), ''); // its example belonged to the old kind
        hint();
      };
      $v('#vaultName').value = entry?.name || '';
      fields();
      // Another kind has other fields: the dialog keeps its top and its bottom edge glides to the new height.
      if (!edit) $v('#vaultKind').addEventListener('change', event => { const next = event.target.value; glideHeight(ctl.card, () => { kind = next; fields(); }); });
      // A fixed field loses its red mark and reason as soon as it is changed.
      layer.addEventListener('input', event => { vaultFieldMessage(event.target.closest?.('.fld.error'), ''); });
      layer.addEventListener('change', event => { vaultFieldMessage(event.target.closest?.('.fld.error'), ''); });
      layer.onsubmit = async event => {
        event.preventDefault();
        const save = $v('#vaultSave'), error = $v('#vaultError');
        if (save.disabled) return; // a double click or a second Enter must not send the entry twice
        error.hidden = true;
        const name = $v('#vaultName').value.trim();
        const wrong = [];
        const mark = (fld, message) => { vaultFieldMessage(fld, message); if (message) wrong.push(fld); };
        mark($v('[data-fld="label"]'), name ? '' : t(`Gib dem Eintrag eine Bezeichnung, zum Beispiel „${VAULT_NAME_EXAMPLES[kind]}“.`, `Give the entry a label, for example “${VAULT_NAME_EXAMPLES[kind]}”.`));
        const values = {};
        for (const input of layer.querySelectorAll('#vaultFields [data-vf]')) {
          const key = input.dataset.vf, text = input.value.trim();
          // A website or key saved before stays as it is: only what is new is checked.
          const old = (key === 'url' || key === 'totp') && text === input.dataset.saved;
          mark(input.closest('.fld'), old ? '' : vaultFieldError(kind, key, text, { keep: 'keep' in input.dataset }));
          if ('remove' in input.dataset) values[key] = null;
          else if (text) values[key] = kind === 'note' ? input.value : text;
          else if ('saved' in input.dataset && input.dataset.saved) values[key] = null; // an emptied visible field is removed
        }
        // The country only when it says something: an address whose facts could not be read keeps its own instead of a default.
        const country = $v('#vaultCountry');
        if (country && (!edit || (facts && country.value !== facts.country))) values.country = country.value;
        if (wrong.length) { wrong[0].querySelector('input, textarea, .select__trigger')?.focus(); return; }
        setBusy(save); layer.setAttribute('aria-busy', 'true');
        let saved;
        try {
          saved = await ask(edit ? `secrets/${encodeURIComponent(entry.id)}` : 'secrets', edit ? 'PATCH' : 'POST', { name, kind, values });
        } catch (failure) {
          setBusy(save, false); layer.removeAttribute('aria-busy');
          // A taken name is a problem of the name field: the reason goes there.
          if (failure?.code === 'name_taken') { mark($v('[data-fld="label"]'), germanError(failure)); $v('#vaultName').focus(); return; }
          error.textContent = germanError(failure); error.hidden = false;
          return;
        }
        ctl.close(true); toast(t('Verschlüsselt gespeichert', 'Saved encrypted'));
        await loadVault().catch(() => {});
        // The new or changed row is where the eye goes next: focus and show it.
        const row = saved?.id && content?.querySelector(`[data-vault-edit="${CSS.escape(saved.id)}"]`);
        if (row && (!document.activeElement || document.activeElement === document.body || content.contains(document.activeElement) || !document.activeElement.isConnected)) { row.focus({ preventScroll: true }); row.scrollIntoView({ block: 'nearest' }); }
      };
    },
  });
}

window.addEventListener('orbit:open-vault', event => { event.preventDefault(); openSettings('vault', 'vault'); });
