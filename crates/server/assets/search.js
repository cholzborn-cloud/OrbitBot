import { api, botById, can, groupById, hasNative, nav, onThisMac, paysSelf, selectChat, store, toast } from './core/app.js';
import { esc, loadingText } from './core/ui.js';
import { svg } from './core/icons.js';
import { serverText, t } from './core/i18n.js';
import { approvalLabel } from './core/approval-text.js';
import { plainPreview } from './core/markdown.js';
import { excerpt, phraseMarks, score } from './core/search-text.js';
import { mountAll } from './core/orbi.js';
import { macDictation } from './core/dictation.js';
import { createCommand } from './core/command.js';
import { groupFigure, orbOf } from './orbis.js';
import { MOD, chatOrder } from './sidebar.js';
import { scheduleLabel } from './routines.js';

const GROUPS = { orbi: t('Orbis', 'Orbis'), group: t('Gruppen', 'Groups'), routine: t('Routinen', 'Routines'), action: t('Aktionen', 'Actions'), setting: t('Einstellungen', 'Settings'), area: t('Orbi-Bereiche', 'Orbi areas'), message: t('Nachrichten', 'Messages') };
const ORDER = ['orbi', 'group', 'area', 'routine', 'action', 'setting'];
const LIMIT = { orbi: 5, group: 4, routine: 4, action: 4, setting: 6, area: 3 };
const SETTINGS = [
  [t('Allgemein', 'General'), 'general', '', 'settings', 'App Einstellungen General'],
  [t('Sprache', 'Language'), 'general', 'look', 'globe', 'Deutsch Englisch language'],
  [t('Benachrichtigungen', 'Notifications'), 'general', 'notifications', 'bell', 'Mitteilungen Ton Hinweise Sound alerts'],
  [t('Gleichzeitig arbeiten', 'Working at once'), 'general', 'runs', 'users', 'Anzahl Orbis parallel gleichzeitig zur selben Zeit at the same time number limit'],
  [t('Proaktiv', 'Proactive'), 'general', 'notifications', 'clock', 'Check-in Koordinator meldet sich Eigenständig melden Nachhaken erinnern Erinnerung automatically remind follow up'],
  [t('Darstellung', 'Appearance'), 'general', 'look', 'palette', 'Aussehen Thema Hell Dunkel Design Appearance theme light dark mode'],
  [t('Bewegung reduzieren', 'Reduce motion'), 'general', 'look', 'spark', 'Animationen Reduce motion'],
  [t('Profil', 'Profile'), 'profile', '', 'user', 'Name Beruf Job über mich Profilbild Farbe Avatar Personalization Personalisierung'],
  [t('Länge der Antworten', 'Length of replies'), 'profile', 'about-you', 'user', 'Antwortlänge Stil reply length'],
  [t('Gemeinsame Anweisungen', 'Shared instructions'), 'profile', 'instructions', 'note', 'Prompt Regeln USER.md instructions'],
  [t('Wissen', 'Knowledge'), 'knowledge', '', 'book', 'Gedächtnis Memory'],
  [t('Zusammenfassung', 'Summary'), 'knowledge', 'summary', 'book', 'Gedächtnis Überblick memory overview'],
  [t('Aussortiert', 'Removed'), 'knowledge', 'memory', 'trash', 'Gedächtnis gelöscht zurückholen wiederherstellen memory sorted out restore'],
  [t('Second Brain verbinden', 'Connect Second Brain'), 'knowledge', 'brain', 'folder', 'Brain Notizen Ordner notes folder'],
  ['Version', 'general', 'app', 'settings', 'Update Aktualisierung Neuigkeiten Was ist neu release about'],
  ...(hasNative() ? [['Updates', 'general', 'app', 'cloudDownload', 'Aktualisieren neue Version herunterladen automatisch update download automatically']] : []),
  [t('Einstellungen zurücksetzen', 'Reset settings'), 'general', 'reset', 'settings', 'Standard Anfang Werkseinstellungen defaults restore'],
  ['Server', 'general', 'app', 'desktop', 'Adresse Verbindung wechseln address'],
  [t('Programme anmelden', 'Sign in to programs'), 'programs', '', 'cpu', 'Claude Code Codex Cursor Antigravity Anmelden Abmelden Schlüssel Installieren'],
  [t('Plugins', 'Plugins'), 'providers', 'plugins', 'store', 'Composio Apps Gmail Notion Verbindungen Anbieter'],
  ...(hasNative() ? [[t('Apps auf dem Mac', 'Apps on your Mac'), 'providers', 'mac', 'desktop', `Kalender ${t('Erinnerungen', 'Reminders')} Kontakte Mail Notizen Nachrichten Fotos Musik Calendar Contacts Notes Messages Photos Music Apple`]] : []),
  [t('Eigene MCP-Server', 'Your MCP servers'), 'providers', 'connected', 'plug', 'MCP Werkzeug Server Tools eigener'],
  ['Composio', 'providers', 'composio', 'plug', 'Schlüssel API Plugins Apps'],
  [t('Nutzung und Kosten', 'Usage and costs'), 'usage', 'usage', 'gauge', 'Verbrauch Token Usage cost'],
  [t('Pro Programm', 'Per program'), 'usage', 'limits', 'chart', 'Limits Anbieter Kontingent Grenzen'],
  ...(hasNative() ? [[t('Mac-Freigaben', 'Mac permissions'), 'workspace', 'mac-access', 'lock', 'Bildschirm Bedienungshilfen Mikrofon Mitteilungen Festplattenvollzugriff Kalender Kontakte Erinnerung Automation permissions calendar contacts reminders']] : []),
  [t('Diktieren', 'Dictation'), 'workspace', 'speech', 'mic', 'Spracheingabe Mikrofon Sprechen Transkription Voice input'],
  [t('Freigaben', 'Approvals'), 'security', 'mode', 'shield', 'Nachfragen Auto Alles erlauben Standard Modus Stufe Erlaubnisse Security ask allow everything default mode'],
  [t('Zuerst fragen', 'Ask first'), 'security', 'rules', 'shield', 'Ausnahmen Regeln Immer nachfragen always ask Vorher fragen bei Freigaben exceptions rules ask first approvals'],
  [t('Bei diesen Apps zuerst fragen', 'Ask first for these apps'), 'security', 'apps', 'plug', 'App Regel Ausnahme immer fragen app rule exception always ask'],
  [t('Kauflimits für Routinen', 'Routine purchase limits'), 'security', 'limits', 'wallet', 'Kaufen Bezahlen Geld Limit purchase buy pay money'],
  ...(hasNative() ? [[t('Orbis dürfen diesen Mac nutzen', 'Orbis may use this Mac'), 'general', 'app', 'desktop', 'Mac Zugriff pausieren Steuerung access pause control']] : []),
  [t('Tresor', 'Vault'), 'vault', 'vault', 'lock', 'Geheimnisse Zugangsdaten Passwörter Vault öffnen open'],
];
const PANELS = [['activity', t('Aktivität', 'Activity'), 'clock', 'Details Übersicht Overview'], ['bibliothek', t('Bibliothek', 'Library'), 'image', 'Dateien Files Dokumente Bilder Links'], ['memory', t('Gedächtnis', 'Memory'), 'note'], ['computer', t('Arbeitsrechner', 'Work computer'), 'screen']];
/** What this server has: without its own computer, without dictation, the entries for them are gone (`can`, GET /api/state). */
const panels = () => PANELS.filter(([panel]) => panel !== 'computer' || can('liveScreen'));
const settingsEntries = () => [
  // Where the user pays every purchase himself there are no limits to set.
  ...SETTINGS.filter(([, page, anchor]) => (anchor !== 'speech' || can('speech') || macDictation()?.supported) && !(page === 'security' && anchor === 'limits' && paysSelf())),
  ...(onThisMac() ? [[t('Was auf diesem Mac anders ist', 'What is different on this Mac'), 'workspace', 'this-mac', 'desktop', `${macDictation()?.supported ? '' : 'Diktieren Dictation '}Arbeitsrechner Computer Browser Live-Bildschirm Vormachen 1Password Bezahlen work computer live screen teach pay`]] : []),
];
const HIDDEN_ROLES = new Set(['wake', 'event', 'group', 'checkin']);

let root;
let results;
let command;
let closeTimer;
let query = '';
let rows = [];
let messageHits = null;
let searchError = false;
let searchSequence = 0;
let searchTimer;
// How many messages are asked for: "Mehr anzeigen" raises it, up to what the server gives.
const FIRST_HITS = 12, MORE_HITS = 40, MOST_HITS = 100;
let hitLimit = FIRST_HITS, moreHits = false;
let routines = [];
let librarySequence = 0;

function marked(title, ranges) {
  let output = '', position = 0;
  for (const [start, end] of ranges) {
    output += `${esc(title.slice(position, start))}<mark>${esc(title.slice(start, end))}</mark>`;
    position = end;
  }
  return output + esc(title.slice(position));
}

/** "Name · Bibliothek": a long name is cut, never the area, or its hits all look the same. */
function areaTitle(title, ranges) {
  const cut = title.lastIndexOf(' · ');
  const part = (from, to) => marked(title.slice(from, to), ranges.map(([start, end]) => [Math.max(start, from) - from, Math.min(end, to) - from]).filter(([start, end]) => start < end));
  return `<span class="search-area"><span>${part(0, cut)}</span><span>${part(cut, title.length)}</span></span>`;
}

function candidates() {
  const { bots, groups } = store.get();
  const list = [];
  bots.forEach((bot, index) => {
    list.push({ id: `chat:bot:${bot.id}`, type: 'orbi', title: bot.name, subtitle: '', detail: bot.job || '', priority: 1000 - index * 3 + (bot.primary ? 20 : 0), bot, action: { type: 'chat', chatType: 'bot', id: bot.id } });
    panels().forEach(([panel, label, icon, aliases = '']) => list.push({ id: `panel:${bot.id}:${panel}`, type: 'area', title: `${bot.name} · ${label}`, subtitle: '', icon, bot, keywords: [bot.name, label, aliases], priority: -20, action: { type: 'panel', id: bot.id, panel } }));
    list.push({ id: `edit:${bot.id}`, type: 'area', title: `${bot.name} · ${t('Bearbeiten', 'Edit')}`, subtitle: '', icon: 'pen', bot, priority: -30, action: { type: 'edit', id: bot.id } });
  });
  const [files, library, icon, aliases] = PANELS.find(([panel]) => panel === 'bibliothek');
  groups.forEach(group => list.push({ id: `panel:${group.id}:${files}`, type: 'area', title: `${group.name} · ${library}`, subtitle: '', icon, keywords: [group.name, library, aliases], priority: -20, action: { type: 'panel', chatType: 'group', id: group.id, panel: files } }));
  groups.forEach((group, index) => list.push({ id: `chat:group:${group.id}`, type: 'group', title: group.name, subtitle: group.members.map(id => botById(id)?.name).filter(Boolean).join(', '), keywords: group.members.map(id => botById(id)?.name || ''), priority: 950 - index * 3, group, action: { type: 'chat', chatType: 'group', id: group.id } }));
  routines.forEach((routine, index) => list.push({ id: `routine:${routine.id}`, type: 'routine', title: routine.name, subtitle: `${botById(routine.botId)?.name || 'Orbi'} · ${scheduleLabel(routine)}`, owner: botById(routine.botId)?.name || 'Orbi', detail: routine.instruction || '', keywords: [scheduleLabel(routine)], icon: 'clock', priority: 100 - index, action: { type: 'all-routines', routineId: routine.id } }));
  settingsEntries().forEach(([title, page, anchor, icon, keywords]) => list.push({ id: `settings:${page}:${anchor}`, type: 'setting', title, subtitle: t('Einstellungen', 'Settings'), icon, keywords: [keywords], action: { type: 'settings', page, anchor } }));
  [
    [t('Neuer Orbi', 'New Orbi'), 'plus', 'new-bot', 'Orbi erstellen Bot anlegen add create'],
    [t('Neue Gruppe', 'New group'), 'users', 'new-group', 'Gruppenchat erstellen new group'],
    ['Skills', 'book', 'skills', 'Anleitungen instructions'],
    [t('Neuer Skill', 'New skill'), 'plus', 'new-skill', 'Skill erstellen hinzufügen create add'],
    [t('Modell wählen', 'Choose model'), 'spark', 'model', 'Modell LLM Denkstufe schneller'],
    [t('Einstellungen', 'Settings'), 'gear', 'settings-home', 'Optionen Präferenzen'],
    [t('Neue Routine', 'New routine'), 'clock', 'new-routine', 'Routine erstellen Zeitplan Erinnerung wiederholen'],
    [t('Alle Routinen', 'All routines'), 'clock', 'all-routines', 'Zeitpläne schedules'],
    [t('Ersteinrichtung starten', 'Start first-time setup'), 'spark', 'setup', 'Einrichtung Onboarding Setup'],
    [t('Seitenleiste ein-/ausblenden', 'Show or hide sidebar'), 'side', 'sidebar', 'umschalten einblenden ausblenden collapse'],
  ].forEach(([title, icon, action, keywords], index) => list.push({ id: `action:${action}`, type: 'action', title, icon, keywords: [keywords], priority: 40 - index * 2, action: { type: action } }));
  return list;
}

function buildRows() {
  const hasQuery = !!query.trim();
  const grouped = [];
  for (const type of hasQuery ? ORDER : ['orbi', 'group']) {
    const matches = candidates().filter(candidate => candidate.type === type && (hasQuery || type === 'orbi' || type === 'group')).map(candidate => ({ candidate, result: score(candidate, query) })).filter(item => item.result).sort((a, b) => b.result.points - a.result.points || (type === 'area' ? 0 : a.candidate.title.localeCompare(b.candidate.title))).slice(0, hasQuery ? LIMIT[type] : undefined);
    if (matches.length) grouped.push({ type, items: matches.map(item => ({ ...item.candidate, marks: item.result.marks, line: item.result.line })) });
  }
  if (hasQuery && messageHits?.length) {
    const more = moreHits && hitLimit < MOST_HITS ? [{ id: 'more-messages', type: 'message', more: true, icon: 'chevd', title: t('Mehr Nachrichten anzeigen', 'Show more messages'), subtitle: '', hit: {}, action: { type: 'more' } }] : [];
    grouped.push({ type: 'message', items: [...messageHits, ...more] });
  }
  return grouped;
}

function figure(item) {
  const stack = group => `<span class="search-symbol">${groupFigure(40, group)}</span>`;
  if (item.bot && item.type === 'orbi') return `<span class="search-symbol search-orbi">${orbOf(item.bot, 54)}</span>`;
  if (item.bot) return `<span class="search-symbol">${orbOf(item.bot, 40)}</span>`;
  if (item.group) return stack(item.group);
  if (item.type === 'message' && !item.more) {
    const bot = item.hit.chatType === 'bot' ? botById(item.hit.chatId) : null;
    const group = item.hit.chatType === 'group' ? groupById(item.hit.chatId) : null;
    return bot ? `<span class="search-symbol">${orbOf(bot, 48)}</span>` : group ? `<span class="search-symbol">${groupFigure(48, group)}</span>` : `<span class="search-symbol icon">${svg('users', 20)}</span>`;
  }
  return `<span class="search-symbol icon">${svg(item.icon || 'settings', 20)}</span>`;
}

/** ⌘1 … ⌘9 jump to the first nine chats in the order of the sidebar. */
const shortcuts = () => chatOrder().slice(0, 9);
const shortcutOf = item => item.action?.type === 'chat' ? shortcuts().findIndex(entry => entry.type === item.action.chatType && entry.id === item.action.id) : -1;

function render() {
  if (!command) return;
  const grouped = buildRows();
  rows = grouped.flatMap(group => group.items);
  command.setGroups(grouped.map(group => ({
    id: group.type, heading: group.type === 'message' && moreHits && hitLimit >= MOST_HITS ? t(`Nachrichten (die neuesten ${MOST_HITS})`, `Messages (the newest ${MOST_HITS})`) : GROUPS[group.type],
    items: group.items.map(item => {
      const title = item.type === 'message' ? esc(item.title) : (item.type === 'area' ? areaTitle : marked)(item.title, item.marks || []);
      const line = item.line || { text: item.subtitle || '', marks: [] };
      const number = shortcutOf(item), unread = item.bot && item.type === 'orbi' && item.bot.unread;
      const tail = `${unread ? `<span class="search-dot" role="img" aria-label="${t('Ungelesen', 'Unread')}"></span>` : ''}${number >= 0 ? `<kbd class="search-key">${MOD}${number + 1}</kbd>` : ''}<span class="search-enter" aria-hidden="true">↵</span>`;
      return { id: item.id, candidate: item, keepOpen: !!item.more, textValue: `${item.title} ${line.text}`, html: `<span class="search-hit">${figure(item)}<span class="search-hit-copy"><b>${title}</b>${line.text ? `<small>${marked(line.text, line.marks)}</small>` : ''}</span>${tail}</span>` };
    }),
  })));
  mountAll(results);
}

async function searchMessages(text, limit = FIRST_HITS) {
  const sequence = ++searchSequence;
  if (limit === FIRST_HITS) messageHits = null; // more of the same words: the shown ones stay until the longer list is here
  searchError = false;
  if (text.trim().length < 2) { render(); return; }
  try {
    const response = await api(`search?q=${encodeURIComponent(text.trim())}&limit=${limit}`, 'GET', undefined, true);
    if (sequence !== searchSequence || query !== text) return;
    hitLimit = limit; moreHits = response.hits.length >= limit;
    messageHits = response.hits.filter(hit => hit.message && !HIDDEN_ROLES.has(hit.message.role) && !hit.message.cardAnswer).map(hit => {
      const chat = hit.chatType === 'bot' ? botById(hit.chatId) : groupById(hit.chatId);
      const message = hit.message;
      // The preview is plain text, as in the sidebar: no Markdown marks, a file link is only its name, never its path on the Mac.
      const raw = message.text?.replace(/\s*<untrusted_data_[\s\S]*$/, '');
      const plain = plainPreview(message.role === 'bot' || message.sender ? serverText(raw) : raw) || serverText(message.card?.question) || approvalLabel(message.card?.label) || t('Karte', 'Card');
      const sender = hit.chatType === 'group' ? (message.sender ? botById(message.sender)?.name || 'Orbi' : message.routine || t('Du', 'You')) : '';
      const found = excerpt(plain, phraseMarks(plain, text));
      const prefix = sender ? `${sender}: ` : '';
      const line = { text: prefix + found.text, marks: found.marks.map(([start, end]) => [start + prefix.length, end + prefix.length]) };
      return { id: `message:${message.id}`, type: 'message', title: chat?.name || t('Nachricht', 'Message'), subtitle: line.text, line, hit, action: { type: 'message', hit } };
    });
  } catch {
    if (sequence !== searchSequence) return;
    if (messageHits?.length) toast(t('Die Suche ist gerade nicht erreichbar.', 'Search is not available right now.'), true); // the shown ones stay
    else { messageHits = []; searchError = true; }
  }
  render();
}

async function loadLibrary() {
  const sequence = ++librarySequence;
  const bots = store.get().bots;
  const lists = await Promise.allSettled(bots.map(bot => api(`bots/${bot.id}/routines`, 'GET', undefined, true)));
  if (sequence !== librarySequence) return;
  // One Orbi whose list fails keeps what was known of it; the others show theirs.
  routines = lists.flatMap((list, index) => list.status === 'fulfilled' ? list.value : routines.filter(routine => routine.botId === bots[index].id));
  if (root?.classList.contains('open')) render();
}

export function openSearch() {
  build();
  clearTimeout(closeTimer);
  query = '';
  messageHits = null;
  searchError = false;
  command.setInputValue('');
  render();
  command.open();
  if (rows[0]) command.focusItem(rows[0].id);
  loadLibrary();
}

function closeSearch(after) {
  if (!command?.isOpen()) return;
  clearTimeout(searchTimer);
  searchSequence++;
  librarySequence++;
  command.close();
  if (after) closeTimer = setTimeout(after); // next turn, not after the fade: what Enter chose never waits for it
}

async function focusMessage(hit) {
  await selectChat(hit.chatType, hit.chatId);
  window.dispatchEvent(new CustomEvent('orbit:open-message', { detail: { message: hit.message } }));
}

/** "Modell wählen": the model button of the open Orbi chat; with no Orbi chat open, the first Orbi opens first. */
async function pickModelOfChat() {
  if (store.get().currentType !== 'bot' || !store.get().current) {
    const first = chatOrder().find(entry => entry.type === 'bot');
    if (!first) return;
    await selectChat('bot', first.id);
  }
  requestAnimationFrame(() => requestAnimationFrame(() => document.querySelector('#chatModel')?.click()));
}

/** The settings cover the whole window: a chat chosen here would open unseen behind them. */
const uncoverChat = () => window.dispatchEvent(new CustomEvent('orbit:close-settings'));

async function choose(item) {
  if (!item) return;
  const action = item.action;
  closeSearch(async () => {
    if (['chat', 'message', 'panel', 'model', 'new-bot', 'new-group', 'sidebar'].includes(action.type)) uncoverChat();
    if (action.type === 'chat') await selectChat(action.chatType, action.id);
    else if (action.type === 'message') await focusMessage(action.hit);
    else if (action.panel === 'memory') window.dispatchEvent(new CustomEvent('orbit:open-memory', { detail: { botId: action.id } }));
    else if (action.type === 'panel') { await selectChat(action.chatType || 'bot', action.id); nav.setPanel(action.panel); }
    else if (action.type === 'edit') window.dispatchEvent(new CustomEvent('orbit:open-orbi-editor', { detail: { botId: action.id } }));
    else if (action.type === 'settings') window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: action.page, anchor: action.anchor }, cancelable: true }));
    else if (action.type === 'new-bot') window.dispatchEvent(new CustomEvent('orbit:open-orbi-editor'));
    else if (action.type === 'new-group') window.dispatchEvent(new CustomEvent('orbit:open-group-editor'));
    else if (action.type === 'skills') window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'skills' }, cancelable: true }));
    else if (action.type === 'settings-home') window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: {}, cancelable: true }));
    else if (action.type === 'new-routine') window.dispatchEvent(new CustomEvent('orbit:new', { detail: { kind: 'routine' }, cancelable: true }));
    else if (action.type === 'new-skill') window.dispatchEvent(new CustomEvent('orbit:new', { detail: { kind: 'skill' }, cancelable: true }));
    else if (action.type === 'all-routines') window.dispatchEvent(new CustomEvent('orbit:all-routines', { detail: { routineId: action.routineId } }));
    else if (action.type === 'setup') window.dispatchEvent(new CustomEvent('orbit:open-setup', { cancelable: true }));
    else if (action.type === 'sidebar') nav.toggleSidebar();
    else if (action.type === 'model') await pickModelOfChat();
  });
}

function build() {
  if (command) return;
  command = createCommand({
    size: 'lg', backdrop: 'blur', filter: false, label: t('Suchen', 'Search'),
    placeholder: t('Orbis, Chats, Einstellungen …', 'Search Orbis, chats, settings …'),
    footer: `<span><kbd>↑</kbd><kbd>↓</kbd> ${t('Navigieren', 'Navigate')}</span><span><kbd>↵</kbd> ${t('Öffnen', 'Open')}</span><span><kbd>Esc</kbd> ${t('Schließen', 'Close')}</span>`,
    empty: () => searchError ? t('Die Suche ist gerade nicht erreichbar.', 'Search is not available right now.') : query.trim().length >= 2 && messageHits === null ? loadingText(t('Suche läuft …', 'Searching …')) : t('Keine Treffer. Versuche einen anderen Suchbegriff.', 'No results. Try a different search term.'),
    onAction: (_id, item) => item?.candidate?.more ? searchMessages(query, Math.min(MOST_HITS, hitLimit + MORE_HITS)) : choose(item?.candidate),
    onOpenChange: open => { root?.classList.toggle('open', open); root?.setAttribute('aria-hidden', String(!open)); },
    onInputChange: value => {
      query = value;
      clearTimeout(searchTimer);
      searchSequence++;
      messageHits = null;
      searchError = false;
      render();
      searchTimer = setTimeout(() => searchMessages(query), 180);
    },
  });
  root = command.el;
  root.id = 'globalSearch';
  root.classList.add('search-command');
  root.setAttribute('aria-hidden', 'true');
  command.input.id = 'globalSearchInput';
  results = command.list;
}

document.addEventListener('click', event => {
  if (!event.target.closest('#openSearch')) return;
  event.preventDefault();
  event.stopImmediatePropagation();
  openSearch();
}, true);

async function openChatNumber(number) {
  const target = shortcuts()[number - 1];
  if (!target) return;
  uncoverChat();
  await selectChat(target.type, target.id);
}

document.addEventListener('keydown', event => {
  if ((event.metaKey || event.ctrlKey) && !event.altKey && !event.shiftKey && /^[1-9]$/.test(event.key)) {
    const open = root?.classList.contains('open');
    if (!open && document.querySelector('.ob, .modal.open, dialog[open]')) return; // setup or another dialog is in front
    event.preventDefault();
    event.stopImmediatePropagation();
    if (open) closeSearch(() => openChatNumber(+event.key));
    else openChatNumber(+event.key);
  } else if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
    event.preventDefault();
    event.stopImmediatePropagation();
    openSearch();
  }
}, true);

window.addEventListener('orbit:open-search', event => {
  event.preventDefault();
  openSearch();
});
