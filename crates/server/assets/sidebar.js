// Old Orbit sidebar (seitenleiste.tsx): pinned Orbi tiles, chat list with live dots and FLIP
// reorder, "Neu" menu, plugins and profile. Full width or mini (88 px).
import { api, botById, changeSidebar, hasNative, nav, onServerEvent, saveSettings, selectChat, showFailure, stateIsLoaded, store, toast } from './core/app.js';
import { isArchivedIn, useNewestMessage, withArchive } from './core/archive.js';
import { $, closePops, confirmDialog, esc, germanError, measure, modal, setBusy, flyTo, ghost, avatar, reducedMotion, ms, curve } from './core/ui.js';
import { svg } from './core/icons.js';
import { serverText, t } from './core/i18n.js';
import { plainPreview } from './core/markdown.js';
import { mountAll, setState, holdJoy, liven } from './core/orbi.js';
import { groupFigure, lookOf, openEditor, openGroupEditor, orbOf, showContextMenu } from './orbis.js';
import { openContextMenu } from './core/context-menu.js';
import { appUpdates, isLooking, onAppUpdates, openUpdate, startAppUpdates, updateLabel } from './core/app-update.js';
import { openWhatsNew, RELEASE, setMainFigure } from './core/whats-new.js';
import { titleWith, unreadLabel, unreadOf } from './core/unread.js';

/** The shortcut key as the person's system names it. */
export const MOD = /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent) ? '⌘' : 'Strg '; // Strg + K / N / B off the Mac
const HIDDEN_ROLES = new Set(['wake', 'event', 'group', 'checkin', 'status']);

const last = new Map(), roles = new Map(), previews = new Map(), groupUnread = new Set(), needs = new Map(), asks = new Map(), loaded = new Set();
// Per chat key the number of the newest message the row shows. Numbers, not times: the lists are sorted by id, and an older
// message that is sent again (its steps, an answered card) is not the news of the chat.
const newest = new Map();
const seen = (key, id) => newest.set(key, Math.max(newest.get(key) || 0, id || 0));
const rows = new Map(), tiles = new Map(), headers = new Map();
// Live events per chat key: a last-messages read that an event overtook is older than what the sidebar already knows.
const touched = new Map();
const touch = key => touched.set(key, (touched.get(key) || 0) + 1);
// Orbis that just finished a run (id -> end of the short done animation). Like the old app, only a real finish
// counts: not a stop, an error or a question card.
const DONE_MS = 2200; // as long as the hop and its ^^ eyes (core/orbi.js)
const done = new Map(), whatWorking = new Set();
// `whatWorking` is also filled while painting; `running` only by events. `landed`: this run posted its final answer.
const running = new Set(), landed = new Set(), stopped = new Set();
/** A run that ended after its answer: the Orbi is glad, in the sidebar and wherever else it is shown. */
function finished(botId) {
  running.delete(botId);
  const answered = landed.delete(botId);
  if (!whatWorking.delete(botId) || needsYou(botId) || !answered || stopped.has(botId)) return;
  done.set(botId, Date.now() + DONE_MS);
  setTimeout(() => { if ((done.get(botId) || 0) <= Date.now()) done.delete(botId); schedule(); }, DONE_MS + 50);
  window.dispatchEvent(new CustomEvent('orbit:orbi-joy', { detail: { botId } }));
}
function heard(botId, message) {
  if (message.error) landed.delete(botId);
  else if (message.msgKind === 'final') landed.add(botId);
}

const time = value => (value ? new Date(value).getTime() || 0 : 0);
const keyOf = (type, id) => `${type}:${id}`;
const isCurrent = key => { const state = store.get(); return !!state.current && keyOf(state.currentType, state.current.id) === key; };
const openCard = card => !!card && (
  card.kind === 'question' ? !card.next && card.picked == null && card.answer == null && !card.skipped && !card.confirmed
    : card.kind === 'handoff' ? card.picked == null
    : ['approval', 'batch'].includes(card.kind) ? card.status === 'pending' : card.kind === 'draft' ? card.status === 'draft' : false);
const keepOpen = (map, botId, id, open) => {
  const ids = map.get(botId) || new Set();
  if (open) ids.add(id); else ids.delete(id);
  if (ids.size) map.set(botId, ids); else map.delete(botId);
};
/** Open approvals are counted by number: some (a purchase limit, an order) stay open after the user writes. */
const approvalOpen = (botId, id, open) => keepOpen(asks, botId, id, open);
/** Open questions, drafts and handoffs are counted by their message: another card says nothing about them. */
const questionOpen = (botId, messageId, open) => keepOpen(needs, botId, messageId, open);
const needsYou = botId => needs.has(botId) || asks.has(botId);

const hand = (name, detail) => window.dispatchEvent(new CustomEvent(name, { detail, cancelable: true }));
const openSettings = (page, anchor) => page === 'suchen' ? hand('orbit:open-search', {})
  : hand('orbit:open-settings', { page, anchor: anchor || null });
// Grey person icon until the person chooses an avatar colour or font under Profil.
const userName = () => { const state = store.get(); return state.appSettings?.name || state.serverState?.me?.name || ''; };
const theme = () => document.documentElement.dataset.theme || '';

const lastAt = entry => last.get(entry.key) || time((entry.bot || entry.group).lastMessageAt);

/** Archived (settings `archived`, core/archive.js): out of the pins and the list until a newer message comes in. */
const archivedNow = entry => isArchivedIn(store.get().archived, entry.key, lastAt(entry));

function entries() {
  const { bots, groups } = store.get();
  const all = [
    ...bots.map(bot => ({ type: 'bot', key: keyOf('bot', bot.id), id: bot.id, name: bot.name, bot })),
    ...groups.map(group => ({ type: 'group', key: keyOf('group', group.id), id: group.id, name: group.name, group })),
  ];
  const main = bots.find(bot => bot.primary) || null;
  const shown = all.filter(entry => !archivedNow(entry));
  // pins null = default: the main Orbi.
  const selected = store.get().pins ?? (main ? [keyOf('bot', main.id)] : []);
  const pinned = selected.map(key => shown.find(entry => entry.key === key)).filter(Boolean);
  const byActivity = items => items.map((entry, index) => ({ entry, index }))
    .sort((a, b) => lastAt(b.entry) - lastAt(a.entry) || a.index - b.index)
    .map(item => item.entry);
  const list = byActivity(shown.filter(entry => !pinned.includes(entry)));
  const archived = byActivity(all.filter(archivedNow));
  // The person's own categories take their Orbis out of the list; what is in none stays below them.
  const sections = categories().map(category => ({ category, items: list.filter(entry => entry.bot && category.botIds.includes(entry.id)) }));
  const rest = list.filter(entry => !sections.some(section => section.items.includes(entry)));
  return { main, pinned, list, all, archived, sections, rest };
}
useNewestMessage(key => { const entry = entries().all.find(item => item.key === key); return entry ? lastAt(entry) : 0; });

/** Chats in the order the sidebar shows them (pins first, then by latest activity); ⌘1 … ⌘9 follow it. */
export function chatOrder() {
  const { pinned, sections, rest } = entries();
  const open = sections.filter(section => !section.category.collapsed).flatMap(section => section.items);
  return [...pinned, ...open, ...rest].map(entry => ({ type: entry.type, id: entry.id }));
}

/* ---- categories (settings `orbiCategories`): own groups of Orbis in the sidebar ---- */
const categories = () => store.get().categories || [];
const categoryOf = botId => categories().find(category => category.botIds.includes(botId)) || null;
const newId = () => `c${Date.now().toString(36)}${Math.random().toString(36).slice(2, 7)}`;

/** The change that puts an Orbi into a category ('' : none); a category that is gone meanwhile changes nothing. A pinned
 *  Orbi loses its pin, else nothing would be seen to move. */
function assignment(botId, id) {
  const key = keyOf('bot', botId), main = store.get().bots.find(bot => bot.primary);
  return state => {
    if (id && !state.categories.some(category => category.id === id)) return state;
    const list = state.categories.map(category => category.id === id
      ? (category.botIds.includes(botId) ? category : { ...category, botIds: [...category.botIds, botId] })
      : (category.botIds.includes(botId) ? { ...category, botIds: category.botIds.filter(member => member !== botId) } : category));
    const pins = state.pins ?? (main ? [keyOf('bot', main.id)] : []);
    return { categories: list, pins: id && pins.includes(key) ? pins.filter(item => item !== key) : state.pins };
  };
}
const assign = (botId, id) => changeSidebar(assignment(botId, id));
const editCategories = edit => changeSidebar(state => ({ ...state, categories: edit(state.categories) }));

/** Moves a category to the place where `other` is now. */
function moveCategory(id, other) {
  const from = categories().findIndex(category => category.id === id), to = categories().findIndex(category => category.id === other);
  if (from < 0 || to < 0 || from === to) return;
  const after = to > from;
  editCategories(list => {
    const moved = list.find(category => category.id === id), rest = list.filter(category => category !== moved), at = rest.findIndex(category => category.id === other);
    if (!moved || at < 0) return list;
    rest.splice(after ? at + 1 : at, 0, moved);
    return rest;
  });
}
/** One place up or down. */
const stepCategory = (id, step) => moveCategory(id, categories()[categories().findIndex(category => category.id === id) + step]?.id);
let folding = null; // the category that was just opened or closed: its rows slip under the heading or come out of it
function toggleCategory(id, instant = false) {
  if (instant) noFlip = true;
  else folding = id;
  const collapsed = !categories().find(category => category.id === id)?.collapsed;
  editCategories(list => list.map(category => category.id === id ? { ...category, collapsed } : category));
}

/** The window for a new or an existing category's name. `botId` goes into the new one. */
function nameCategory(category = null, botId = null) {
  const title = category ? t('Kategorie umbenennen', 'Rename category') : t('Neue Kategorie', 'New category');
  modal({
    title, form: true,
    body: `<label class="fld"><span>${esc(t('Name', 'Name'))}</span><input class="field" name="name" maxlength="60" required autocomplete="off" autofocus value="${esc(category?.name || '')}"></label>
      <p class="dialog-error" role="alert"></p>`,
    foot: `<button type="button" class="btn quiet" data-close>${esc(t('Abbrechen', 'Cancel'))}</button><button type="submit" class="btn primary">${esc(category ? t('Speichern', 'Save') : t('Anlegen', 'Create'))}</button>`,
    onOpen: (layer, ctl) => {
      const made = { id: newId(), collapsed: false, botIds: [] }, join = botId && assignment(botId, made.id);
      layer.addEventListener('submit', async event => {
        event.preventDefault();
        const name = layer.querySelector('[name="name"]').value.trim(), line = layer.querySelector('.dialog-error'), button = layer.querySelector('[type="submit"]');
        if (!name || button.disabled) return;
        line.textContent = '';
        const gone = () => category && !categories().some(item => item.id === category.id);
        const goneText = t('Diese Kategorie gibt es nicht mehr. Sie wurde inzwischen gelöscht.', 'This category no longer exists. It was deleted in the meantime.');
        if (gone()) { showFailure(line, goneText); return; }
        setBusy(button);
        // The new category and its Orbi are one change: refused, nothing is left behind.
        const failed = await changeSidebar(category ? state => ({ ...state, categories: state.categories.map(item => item.id === category.id ? { ...item, name } : item) }) : state => {
          const next = { ...state, categories: [...state.categories.filter(item => item.id !== made.id), { ...made, name }] };
          return join ? join(next) : next;
        }, true);
        // Not saved: the window stays with the name in it, like the ones for an Orbi and a group.
        // The same when the save itself found out that another window had deleted the category.
        if (failed || gone()) { setBusy(button, false); showFailure(line, failed ? germanError(failed) : goneText); } else ctl.close(true);
      });
    },
  });
}

async function deleteCategory(category) {
  const yes = await confirmDialog({
    title: t('Kategorie löschen?', 'Delete category?'),
    text: t(`„${category.name}“ verschwindet. Die Orbis darin bleiben.`, `“${category.name}” goes away. The Orbis in it stay.`),
    confirm: t('Löschen', 'Delete'), cancel: t('Abbrechen', 'Cancel'), danger: true,
  });
  if (yes) editCategories(list => list.filter(item => item.id !== category.id));
}

/** The menu of a category's heading (right-click, long press or the menu key). */
function categoryMenu(id, position) {
  const index = categories().findIndex(category => category.id === id), category = categories()[index];
  if (!category) return;
  closePops();
  openContextMenu(position, {
    label: t(`Menü für ${category.name}`, `Menu for ${category.name}`),
    placement: 'bottom start', offset: position instanceof Element ? 8 : 2,
    items: [
      { id: 'rename', icon: 'pen', label: t('Umbenennen', 'Rename') },
      { id: 'up', icon: 'upCircle', label: t('Nach oben', 'Move up'), disabled: index === 0 },
      { id: 'down', icon: 'chevd', label: t('Nach unten', 'Move down'), disabled: index === categories().length - 1 },
      { type: 'separator' },
      { id: 'delete', icon: 'trash', label: t('Kategorie löschen', 'Delete category'), danger: true },
    ],
    onAction: action => {
      if (action === 'rename') nameCategory(category);
      else if (action === 'delete') deleteCategory(category);
      else stepCategory(id, action === 'up' ? -1 : 1);
    },
  });
}

/** The rows an Orbi's own menu gets in the sidebar. */
function categoryItems(botId) {
  const current = categoryOf(botId);
  return [{
    id: 'category', icon: 'bookmark', label: t('In Kategorie', 'Category'),
    items: [
      ...categories().map(category => ({ id: `cat:${category.id}`, label: category.name, icon: category === current ? 'check' : '<svg viewBox="0 0 16 16" aria-hidden="true"></svg>' })),
      ...(categories().length ? [{ type: 'separator' }] : []),
      { id: 'cat-new', icon: 'plus', label: t('Neue Kategorie …', 'New category …') },
      ...(current ? [{ id: 'cat-out', icon: 'undo', label: t('Aus der Kategorie nehmen', 'Remove from category') }] : []),
    ],
  }];
}
function categoryAction(botId, action) {
  if (action === 'cat-new') nameCategory(null, botId);
  else if (action === 'cat-out') assign(botId, '');
  else assign(botId, action.slice(4));
}

function preview(entry) {
  if (entry.bot) {
    const bot = entry.bot;
    if (bot.working && !bot.paused) return serverText(bot.status) || t('Arbeitet …', 'Working …');
    if (bot.paused) return t('Pausiert', 'Paused');
    // Messages between Orbis and routine prompts are internal text: show a plain line instead.
    const role = roles.get(entry.key);
    if (bot.preview && (role === 'peer' || role === 'reply' || role === 'sent')) return t('Hat mit anderen Orbis gesprochen', 'Talked to other Orbis'); // past tense: the last message, not ongoing work
    if (bot.preview && role === 'routine') return t('Routine ausgeführt', 'Routine ran');
    return plainPreview(serverText(bot.preview)) || bot.job || t('Bereit für eine Aufgabe', 'Ready for a task');
  }
  const members = entry.group.members.map(id => botById(id)?.name).filter(Boolean);
  if (!members.length) return t('Keine Orbis mehr. Füge einen Orbi hinzu.', 'No Orbis left. Add an Orbi.');
  if (members.length < 2) return t('Nur noch ein Orbi: Orbi hinzufügen oder Gruppe löschen', 'Only one Orbi left: add an Orbi or delete the group'); // said where the group is, not only inside
  return previews.get(entry.key) || members.join(', ') || t('Gruppenchat', 'Group chat');
}

// New messages of a chat; a group without a count from the server is one while `groupUnread` marks it.
const unreadCount = entry => entry.bot ? unreadOf(entry.bot)
  : typeof entry.group.unread === 'number' ? unreadOf(entry.group) : groupUnread.has(entry.group.id) ? 1 : 0;

function dot(entry) {
  if (entry.bot && needsYou(entry.bot.id)) return 'needs-you';
  if (isCurrent(entry.key) && !document.body.classList.contains('pair-open')) return null; // behind the pair page it is not seen
  if (unreadCount(entry) > 0) return 'done';
  return null;
}

// The browser tab shows how many messages wait in all chats, "(3) OrbitBot …". Set right away in schedule() and not in
// the frame-timed render: a hidden tab gets no animation frames, and that is when the title matters.
function paintTitle() {
  const total = entries().all.reduce((sum, entry) => sum + unreadCount(entry), 0);
  const title = titleWith(document.title, total);
  if (document.title !== title) document.title = title;
}

// Figure animation per state (old app: useOrbiZustand), most important first: waits for the person (open card)
// > works > just finished > chat is open > idle (rest gaze, follows the pointer on hover).
function figureState(entry) {
  const bot = entry.bot;
  if (bot) {
    if (needsYou(bot.id)) return 'waiting';
    if (bot.working && !bot.paused) { whatWorking.add(bot.id); return 'working'; }
    if (!bot.paused && (done.get(bot.id) || 0) > Date.now()) return 'done';
  }
  return isCurrent(entry.key) ? 'blick' : 'normal';
}

// A group is its member Orbis, stacked: the one group avatar of the app (orbis.js groupFigure).
const figure = (entry, size) => entry.bot ? orbOf(entry.bot, size) : groupFigure(size, entry.group);
const lookKey = (entry, size) => `${size}|${theme()}|${entry.bot ? `${JSON.stringify(lookOf(entry.bot))}|${entry.bot.primary}` : `group|${(entry.group?.members || []).map(id => { const bot = botById(id); return bot ? JSON.stringify(lookOf(bot)) : id; }).join()}`}`;
// "Hauptorbi-Stern" (old app, HauptStern): round gelborange badge, 2 px ring in the sidebar colour,
// white filled star at 55 % of the badge, bottom-right of the figure. 18 px on the big tile, 14 px on small figures.
const star = size => `<span class="sb-star${size > 14 ? ' large' : ''}" role="img" title="${t('Koordinator', 'Coordinator')}" aria-label="${t('Koordinator', 'Coordinator')}">${svg('star-fill', Math.round(size * .5))}</span>`;
const dotLabel = (value, entry) => value === 'done' ? unreadLabel(unreadCount(entry)) : t('Braucht dich', 'Needs you');
// A plain dot, however many messages wait; how many says only its label.
function dotMarkup(value, ring, entry) {
  if (!value) return '';
  const label = dotLabel(value, entry);
  return `<span class="sb-dot${ring ? ' ring' : ''}" data-dot="${value}" role="img" title="${label}" aria-label="${label}"></span>`;
}

function element(map, entry, build) {
  let el = map.get(entry.key);
  if (!el) {
    el = document.createElement('button');
    el.type = 'button';
    el.dataset.key = entry.key;
    el.innerHTML = build;
    el.addEventListener('click', () => { closePops(); selectChat(entry.type, entry.id); });
    el.addEventListener('contextmenu', event => {
      event.preventDefault();
      const fromKeyboard = !event.clientX && !event.clientY;
      showContextMenu(entry.type, entry.id, fromKeyboard ? { anchor: el } : { x: event.clientX, y: event.clientY },
        entry.type === 'bot' ? { items: categoryItems(entry.id), onAction: action => categoryAction(entry.id, action) } : null);
    });
    el.dataset.followHost = ''; // its figures look at the pointer while it is over this tile or row (core/orbi.js)
    map.set(entry.key, el);
  }
  return el;
}

function paintFigure(el, entry, size, ring) {
  const holder = el.querySelector('.sb-fig');
  const look = lookKey(entry, size);
  if (holder.dataset.look !== look) {
    holder.dataset.look = look;
    holder.innerHTML = `${figure(entry, size)}${entry.bot?.primary ? star(size > 40 ? 18 : 14) : ''}<span class="sb-mini-dot"></span>`;
  }
  const value = dot(entry);
  holder.querySelector('.sb-mini-dot').innerHTML = ring ? dotMarkup(value, true, entry) : '';
  const state = figureState(entry);
  holder.querySelectorAll('.orbi').forEach(o => { o.dataset.state = state; if (o._orbi) setState(o._orbi, state); });
  return value;
}

/** Where an element sits inside the sidebar card, from layout offsets (not from transforms, so a row that is mid-FLIP counts at its final place). */
function offsetIn(root, element) {
  let x = 0, y = 0;
  for (let node = element; node && node !== root; node = node.offsetParent) { x += node.offsetLeft; y += node.offsetTop; }
  return { x, y };
}

/**
 * The ONE selection highlight of the sidebar: a pinned tile and a list row are chosen by the same element, which glides (translate and
 * scale only) from the old choice to the new one wherever they are. Rows scroll under it: it follows the scroll and is clipped to the list.
 */
let typed = false;
function placeSelect(instant) {
  const side = $('#sidebar'), slider = $('#sbSelect');
  if (!side || !slider) return;
  const target = side.querySelector('.sb-tile[aria-current="true"], .sb-row[aria-current="true"]');
  if (!target?.offsetWidth) { slider.classList.remove('on'); delete slider.dataset.key; return; }
  const scroller = side.querySelector('.sb-scroll');
  const isRow = target.classList.contains('sb-row');
  let { x, y } = offsetIn(side, target);
  if (isRow) y -= scroller.scrollTop;
  const width = target.offsetWidth, height = target.offsetHeight;
  const key = `${width}|${height}|${x}|${y}`;
  if (typed && slider.dataset.chat !== target.dataset.key) instant = true;
  slider.dataset.chat = target.dataset.key;
  if (slider.dataset.key !== key) {
    const was = slider.classList.contains('on') && slider.dataset.key;
    let from = null;
    if (was && !instant && !reducedMotion()) {
      const matrix = new DOMMatrixReadOnly(getComputedStyle(slider).transform);
      from = { x: matrix.e, y: matrix.f, sx: matrix.a * (parseFloat(slider.style.width) || width) / width, sy: matrix.d * (parseFloat(slider.style.height) || height) / height }; // the old size too
    }
    slider.getAnimations().forEach(animation => animation.cancel());
    slider.style.width = `${width}px`;
    slider.style.height = `${height}px`;
    slider.style.transform = `translate(${x}px, ${y}px)`;
    slider.dataset.key = key;
    if (from) {
      slider.animate([
        { transform: `translate(${from.x}px, ${from.y}px) scale(${from.sx}, ${from.sy})` },
        { transform: `translate(${x}px, ${y}px)` },
      ], { duration: ms(280), easing: curve('orbit-ease-out') });
    }
  }
  slider.classList.toggle('appear', !slider.classList.contains('on'));
  slider.classList.add('on');
  // A row scrolled partly out of the list is cut off at the list's edge.
  if (isRow) {
    const top = offsetIn(side, scroller).y;
    const cutTop = Math.max(0, top - y), cutBottom = Math.max(0, y + height - (top + scroller.clientHeight));
    slider.style.clipPath = cutTop || cutBottom ? `inset(${cutTop}px 0 ${cutBottom}px 0)` : '';
  } else slider.style.clipPath = '';
}

/** The first two characters as a person sees them: an emoji or a flag stays whole. */
const shortName = name => (Intl.Segmenter ? [...new Intl.Segmenter().segment(name)].map(part => part.segment) : [...name]).slice(0, 2).join('');

/** The heading of a category (its Orbis' news shows on it while it is collapsed); the id '' is the heading of the rest. */
function paintHeader(category, items) {
  let el = headers.get(category.id);
  if (!el) {
    el = document.createElement(category.id ? 'button' : 'div');
    if (category.id) el.type = 'button';
    el.className = category.id ? 'sb-cat' : 'sb-cat sb-cat-rest';
    el.dataset.cat = category.id;
    el.dataset.flip = `cat-${category.id}`;
    el.innerHTML = `<span class="sb-cat-chev" aria-hidden="true">${category.id ? svg('chevd', 12) : ''}</span><span class="sb-cat-name"></span><span class="sb-cat-short" aria-hidden="true"></span><span class="sb-cat-end"></span>`;
    if (category.id) {
      // Enter and Space press the heading too (a click without a pointer): the keyboard gets no motion.
      el.addEventListener('click', event => { closePops(); toggleCategory(category.id, event.detail === 0); });
      el.addEventListener('contextmenu', event => {
        event.preventDefault();
        categoryMenu(category.id, !event.clientX && !event.clientY ? el : { x: event.clientX, y: event.clientY });
      });
      el.addEventListener('keydown', event => {
        if (event.altKey && (event.key === 'ArrowUp' || event.key === 'ArrowDown')) {
          event.preventDefault();
          noFlip = true;
          stepCategory(category.id, event.key === 'ArrowUp' ? -1 : 1);
        }
      });
    }
    headers.set(category.id, el);
  }
  el.querySelector('.sb-cat-name').textContent = category.name;
  el.querySelector('.sb-cat-short').textContent = shortName(category.name);
  el.title = category.name;
  const hidden = category.collapsed ? items : [];
  const waiting = hidden.some(entry => dot(entry) === 'needs-you');
  const count = hidden.reduce((sum, entry) => sum + (dot(entry) === 'done' ? unreadCount(entry) : 0), 0);
  const end = waiting ? `<span class="sb-dot" data-dot="needs-you" role="img" aria-label="${t('Braucht dich', 'Needs you')}"></span>`
    : count ? `<span class="sb-dot" data-dot="done" role="img" aria-label="${esc(unreadLabel(count))}"></span>` : '';
  el.querySelector('.sb-cat-end').innerHTML = end;
  if (category.id) el.setAttribute('aria-expanded', String(!category.collapsed));
  return el;
}

function render() {
  const side = $('#sidebar');
  if (!side?.querySelector('#sbList')) return;
  const mini = document.body.classList.contains('mini');
  const { pinned, archived, sections, rest } = entries();
  const before = measure(side);

  const pinBox = $('#sbPins');
  pinBox.hidden = !pinned.length;
  pinBox.classList.toggle('many', pinned.length > 1);
  const pinKeys = new Set(pinned.map(entry => entry.key));
  for (const [key, el] of tiles) if (!pinKeys.has(key)) { el.remove(); tiles.delete(key); }
  pinned.forEach((entry, index) => {
    const el = element(tiles, entry, '<span class="sb-fig"></span><span class="sb-name" data-flip-text></span>');
    el.className = 'sb-tile';
    el.dataset.flip = `tile-${entry.key}`;
    el.title = entry.name;
    if (isCurrent(entry.key)) el.setAttribute('aria-current', 'true'); else el.removeAttribute('aria-current');
    el.querySelector('.sb-name').textContent = entry.name;
    const value = paintFigure(el, entry, mini ? 36 : 64, true);
    el.setAttribute('aria-label', [entry.name, value && dotLabel(value, entry)].filter(Boolean).join(', '));
    if (pinBox.children[index] !== el) pinBox.insertBefore(el, pinBox.children[index] || null);
  });

  const listBox = $('#sbList');
  // A heading or row that moves up is taken out and put back, which drops the keyboard focus: it is given back below.
  const focused = listBox.contains(document.activeElement) ? document.activeElement : null;
  // The list in the order it is seen: each category's heading with its Orbis (none while collapsed), then the rest.
  const shownRows = [], nodes = [];
  for (const { category, items } of sections) {
    nodes.push({ header: category, items });
    if (!category.collapsed) for (const entry of items) { nodes.push({ entry, cat: category.id }); shownRows.push(entry); }
  }
  if (sections.length && rest.length) nodes.push({ header: { id: '', name: t('Weitere', 'Others') }, items: rest });
  for (const entry of rest) { nodes.push({ entry, cat: '' }); shownRows.push(entry); }
  const listKeys = new Set(shownRows.map(entry => entry.key));
  const fold = folding !== null && !noFlip && !reducedMotion() ? folding : null;
  folding = null;
  if (fold !== null) listBox.querySelectorAll(`[data-fold="${CSS.escape(fold)}"]`).forEach(el => el.remove());
  // Copies are made while every row still stands where it stood.
  const leaving = fold === null ? [] : [...rows].filter(([key, el]) => !listKeys.has(key) && el.dataset.cat === fold).map(([, el]) => {
    const copy = still(ghost(el, listBox));
    copy.dataset.fold = fold;
    return copy;
  });
  for (const [key, el] of rows) if (!listKeys.has(key)) { el.remove(); rows.delete(key); }
  const headerKeys = new Set(nodes.filter(node => node.header).map(node => node.header.id));
  for (const [id, el] of headers) if (!headerKeys.has(id)) { el.remove(); headers.delete(id); }
  const arriving = [];
  nodes.forEach((node, index) => {
    let el;
    if (fold !== null && node.entry && node.cat === fold && !rows.has(node.entry.key)) arriving.push(`row-${node.entry.key}`);
    if (node.header) el = paintHeader(node.header, node.items);
    else {
      const { entry } = node;
      el = element(rows, entry, '<span class="sb-fig"></span><span class="sb-txt" data-flip-text><b></b><small></small></span><span class="sb-end"></span>');
      el.className = 'sb-row';
      el.dataset.flip = `row-${entry.key}`;
      el.dataset.cat = node.cat;
      el.title = entry.name;
      const current = isCurrent(entry.key);
      if (current) el.setAttribute('aria-current', 'true'); else el.removeAttribute('aria-current');
      el.classList.toggle('live', !!entry.bot?.working && !entry.bot.paused);
      el.querySelector('b').textContent = entry.name;
      el.querySelector('small').textContent = preview(entry);
      const value = paintFigure(el, entry, 36, mini);
      // A button named by its own text: name, state and preview (the label used to hide the last two).
      el.setAttribute('aria-label', [entry.name, value && dotLabel(value, entry), el.querySelector('small').textContent].filter(Boolean).join(', '));
      el.querySelector('.sb-end').innerHTML = mini ? '' : dotMarkup(value, false, entry);
    }
    // Move only when needed: re-inserting a focused row would drop keyboard focus.
    if (listBox.children[index] !== el) listBox.insertBefore(el, listBox.children[index] || null);
  });
  // At the end of the list, so that the places the rows are put in (`children[index]`) stay right.
  for (const copy of leaving) {
    listBox.append(copy);
    const away = copy.animate([{ opacity: 1, translate: '0 0' }, { opacity: 0, translate: '0 -8px' }], { duration: ms(150), easing: curve('orbit-ease-out'), fill: 'forwards' });
    away.finished.then(() => copy.remove(), () => copy.remove());
  }
  if (focused?.isConnected && document.activeElement !== focused) focused.focus({ preventScroll: true });
  const archiveRow = $('#sbArchive');
  archiveRow.hidden = !archived.length;
  archiveRow.querySelector('small').textContent = archived.length ? t(`${archived.length} ${archived.length === 1 ? 'Chat' : 'Chats'}`, `${archived.length} ${archived.length === 1 ? 'chat' : 'chats'}`) : '';
  archiveRow.setAttribute('aria-label', t(`Archiviert, ${archived.length} ${archived.length === 1 ? 'Chat' : 'Chats'}`, `Archived, ${archived.length} ${archived.length === 1 ? 'chat' : 'chats'}`));
  placeSelect(noFlip);
  $('#sbEmpty').hidden = !stateIsLoaded() || store.get().bots.length > 0; // the empty start value before the first state is not "no Orbis"

  const name = userName();
  $('#sbProfileName').textContent = name || t('Ich', 'Me');
  const settings = store.get().appSettings;
  const look = avatar(name || '?', false, settings); // the same monogram as the profile menu and Settings
  const avatarBox = $('#sbProfileAvatar');
  if (avatarBox.dataset.look !== look) { avatarBox.innerHTML = look; avatarBox.dataset.look = look; }
  $('#sbProfile').title = [name, t('Profil und Einstellungen', 'Profile and settings')].filter(Boolean).join(' · ');

  mountAll(side);
  const landing = flight;
  flight = null;
  if (landing) before.set(landing.id, landing.rect);
  // flyTo stops whatever still moves, so only for a list that really changed: the saved answer of the server would otherwise
  // cut off a heading that opens or a row on its way home.
  const order = [...side.querySelectorAll('[data-flip]')].map(el => el.dataset.flip).join();
  if (noFlip) noFlip = false;
  else if (landing || order !== flownOrder) flyTo(side, before, false, { skip: new Set(arriving), spring: landing?.id });
  flownOrder = order;
  // An Orbi whose row moves up with its answer hops once it has mostly arrived.
  for (const row of side.querySelectorAll('[data-flip]')) {
    const from = before.get(row.dataset.flip), figure = from && row.querySelector('.orbi')?._orbi;
    if (figure?.state === 'done' && row.getAnimations().length) holdJoy(figure, ms(200) / 1000);
  }
  // Set down: its figures answer once the flight is over.
  if (landing) side.querySelectorAll(`[data-flip="${CSS.escape(landing.id)}"] .orbi`).forEach(o => liven(o._orbi, 'drop', ms(280) / 1000));
  // What was thrown stays a solid card until it has landed: it crosses other rows.
  const thrown = landing && side.querySelector(`[data-flip="${CSS.escape(landing.id)}"]`);
  const flying = thrown?.getAnimations();
  if (flying?.length) {
    thrown.classList.add('landing');
    const rest = () => thrown.classList.remove('landing');
    Promise.all(flying.map(animation => animation.finished)).then(rest, rest);
  }
  arriving.forEach((id, i) => listBox.querySelector(`[data-flip="${CSS.escape(id)}"]`)?.animate(
    [{ opacity: 0, translate: '0 -8px' }, { opacity: 1, translate: '0 0' }],
    { duration: ms(220), delay: ms(70 + 25 * Math.min(i, 5)), easing: curve('orbit-ease-out'), fill: 'backwards' },
  ));
}

/** A copy of a row or heading that only is seen: no query, screen reader or later paint takes it for the real one. */
function still(copy) {
  for (const name of ['data-flip', 'data-key', 'data-cat', 'data-follow-host', 'aria-current', 'aria-label', 'aria-expanded', 'title', 'id', 'role']) copy.removeAttribute(name);
  copy.querySelectorAll('.orbi').forEach(figure => figure.removeAttribute('data-orbi')); // it holds its pose (mountAll)
  copy.setAttribute('aria-hidden', 'true');
  copy.setAttribute('inert', '');
  return copy;
}

let flownOrder = ''; // the data-flip keys of the last paint, in order
let frame = 0, noFlip = false; // noFlip: the sidebar toggle glides as a whole (layoutGlide in ui.js), so the list must not FLIP on top of it
const schedule = () => { paintTitle(); if (!frame && !drag) frame = requestAnimationFrame(() => { frame = 0; render(); }); };

/* Dragging an Orbi onto a category, or a heading to another place. Pointer events (the Mac's web view drags badly
   with HTML5), from 6 px on; Escape cancels; the list holds still meanwhile and the click that follows is swallowed. */
let drag = null;
let flight = null; // { id, rect }: where a dropped row or heading flies from (render)

/** The copy glides to `to` (its box), for the glide back and into a closed category. */
function glide(copy, to, end, after) {
  const from = copy.getBoundingClientRect();
  const animation = copy.animate([
    { translate: copy.style.translate, scale: getComputedStyle(copy).scale, opacity: 1 },
    { translate: `${to.left}px ${to.top + (to.height - from.height) / 2}px`, ...end },
  ], { duration: ms(220), easing: curve('orbit-ease-out'), fill: 'forwards' });
  const done = () => { copy.remove(); after?.(); };
  animation.finished.then(done, done);
}
/** Eats the click that a release brings right after it. */
function swallowClick() {
  const swallow = click => { click.stopPropagation(); click.preventDefault(); };
  addEventListener('click', swallow, { capture: true, once: true });
  setTimeout(() => removeEventListener('click', swallow, true), 50);
}
function swallowClickAfterRelease() {
  const release = event => {
    for (const type of ['pointerup', 'pointercancel', 'pointerdown']) removeEventListener(type, release, true);
    if (event.type === 'pointerup') swallowClick(); // a new press or a lost pointer brings no click to eat
  };
  for (const type of ['pointerup', 'pointercancel', 'pointerdown']) addEventListener(type, release, true);
}
const dropTarget = (x, y) => {
  const scroller = $('#sidebar .sb-scroll'), hit = document.elementFromPoint(x, y);
  if (!hit || !scroller.contains(hit)) return null;
  return hit.closest('[data-cat]')?.dataset.cat ?? ''; // below the list: out of every category
};
function startDrag(event) {
  if (event.button !== 0 || event.pointerType === 'touch' || !categories().length) return;
  const item = event.target.closest('.sb-row, button.sb-cat');
  if (!item) return;
  const botId = item.classList.contains('sb-row') ? (item.dataset.key?.startsWith('bot:') ? item.dataset.key.slice(4) : '') : null;
  if (botId === '') return; // a group belongs to no category
  const start = { x: event.clientX, y: event.clientY };
  const box = item.getBoundingClientRect(), grip = { x: start.x - box.left, y: start.y - box.top };
  let held = null, over = null;
  const mark = id => {
    if (id === over) return;
    over = id;
    for (const el of $('#sbList').querySelectorAll('[data-cat]')) el.classList.toggle('drop', el.classList.contains('sb-cat') && id !== null && el.dataset.cat === id);
  };
  const move = next => {
    if (!drag && Math.hypot(next.clientX - start.x, next.clientY - start.y) < 6) return;
    if (!drag) {
      drag = item;
      document.querySelectorAll('.sb-ghost').forEach(copy => copy.remove()); // one still on its way back
      // The row itself is lifted off the list. It stays inside the sidebar, whose rules dress it.
      held = still(item.cloneNode(true));
      held.classList.add('sb-ghost');
      held.style.width = `${box.width}px`;
      held.style.height = `${box.height}px`;
      $('#sidebar').append(held);
      item.classList.add('dragging');
      document.body.classList.add('sb-dragging');
      if (!reducedMotion()) { held.getBoundingClientRect(); held.classList.add('lifted'); }
    }
    held.style.translate = `${next.clientX - grip.x}px ${next.clientY - grip.y}px`;
    mark(dropTarget(next.clientX, next.clientY));
  };
  const end = up => {
    removeEventListener('pointermove', move); removeEventListener('pointerup', end); removeEventListener('pointercancel', end); removeEventListener('keydown', key, true);
    if (!drag) return;
    const target = up?.type === 'pointerup' ? dropTarget(up.clientX, up.clientY) : null;
    mark(null); document.body.classList.remove('sb-dragging');
    drag = null;
    const drops = target !== null && (botId ? true : target !== '' && target !== item.dataset.cat);
    const closed = drops && botId && categories().find(category => category.id === target)?.collapsed;
    const put = () => item.classList.remove('dragging');
    if (reducedMotion()) { held.remove(); put(); }
    else if (closed) { glide(held, headers.get(target).getBoundingClientRect(), { scale: '.9', opacity: 0 }); put(); }
    else if (drops) { flight = { id: item.dataset.flip, rect: held.getBoundingClientRect() }; held.remove(); put(); }
    else glide(held, item.getBoundingClientRect(), { scale: '1', opacity: 1 }, put);
    if (up) swallowClick(); else swallowClickAfterRelease(); // Escape: the button is still down
    if (target !== null) {
      if (botId) assign(botId, target);
      else if (target) moveCategory(item.dataset.cat, target);
    }
    schedule();
  };
  const key = press => { if (press.key === 'Escape') { press.preventDefault(); press.stopPropagation(); end(); } };
  addEventListener('pointermove', move); addEventListener('pointerup', end); addEventListener('pointercancel', end); addEventListener('keydown', key, true);
}

async function loadLast(entry) {
  if (loaded.has(entry.key)) return;
  loaded.add(entry.key);
  const mark = touched.get(entry.key) || 0;
  try {
    const list = await api(`${entry.type === 'bot' ? 'bots' : 'groups'}/${entry.id}/messages?limit=12`, 'GET', undefined, true);
    const visible = list.filter(message => !HIDDEN_ROLES.has(message.role) && !message.cardAnswer && !message.statusAsk && message.kind !== 'status_answer' && message.kind !== 'status_ask');
    const message = visible[visible.length - 1];
    if (!message) return;
    // Only an older line came again while the list was on its way (its steps): the list's newest message is the news.
    const known = newest.get(entry.key), ahead = known != null && message.id > known;
    seen(entry.key, message.id);
    if (ahead || !last.has(entry.key)) last.set(entry.key, time(message.at));
    // A live event that came while the list was on its way is newer: what it set or cleared (role, group preview, open card mark) stays.
    const overtaken = (touched.get(entry.key) || 0) !== mark;
    if (entry.type === 'bot' && (ahead || !roles.has(entry.key))) roles.set(entry.key, message.role);
    if (entry.type === 'group' && (ahead || !overtaken && !previews.has(entry.key))) previews.set(entry.key, groupPreview(message));
    if (entry.type === 'bot' && !overtaken) markOpenCards(entry.id, visible);
    schedule();
  } catch { loaded.delete(entry.key); }
}

/** The open cards in a list the server sent, marked as onEvent marks them live: a line the Orbi wrote after its card changes
 *  nothing, a message of the user closes a question but not an approval. */
function markOpenCards(botId, list) {
  const waits = new Set();
  for (const message of list) {
    if (message.role === 'user') waits.clear();
    if (message.role !== 'bot' || !openCard(message.card)) continue;
    if (message.card.approvalId != null) approvalOpen(botId, message.card.approvalId, true); else waits.add(message.id);
  }
  for (const id of waits) questionOpen(botId, id, true);
}

/** The server sends a line again with `cardAnswer` to take it away (a silent routine). When that line is what the row
 *  shows, its preview, time and place go back to what the chat still holds. */
function takenBack(type, id, message) {
  const key = keyOf(type, id);
  if (message.id !== newest.get(key)) return;
  for (const map of [last, previews, roles, newest, loaded]) map.delete(key);
  loadLast({ type, id, key });
}

// Figma 01_01: "Nova: Passt das so?"; The user's own messages show without a name.
function groupPreview(message) {
  const sender = message.routine || message.sender && botById(message.sender)?.name;
  const text = message.routine ? message.text.replace(/\s*<untrusted_data_[\s\S]*$/, '') : sender ? serverText(message.text) : message.text;
  // A mail draft or a file can come without words: then its subject, its text or its name.
  const { subject, body } = message.card || {};
  const plain = plainPreview(text || subject || body || message.attachments?.[0]?.name || '');
  return sender ? `${sender}: ${plain}` : plain;
}

function onEvent(value) {
  if (value.type === 'message' && value.message) {
    const message = value.message, key = keyOf('bot', message.botId);
    touch(key);
    if (message.role === 'bot') heard(message.botId, message);
    if (message.cardAnswer) takenBack('bot', message.botId, message);
    else if (!HIDDEN_ROLES.has(message.role) && !message.statusAsk) {
      last.set(key, Math.max(last.get(key) || 0, time(message.at) || Date.now()));
      if (message.id >= (newest.get(key) || 0)) roles.set(key, message.role); // an older handoff or routine line sent again
      seen(key, message.id);
    }
    // An answer given on a card closes only that card, which the server sends again; a message the user writes closes all
    // before it. The server sends it again once the Orbi has heard it: that closes no question asked since.
    if (message.role === 'user' && !message.statusAsk && !message.cardAnswer) [...needs.get(message.botId) || []].filter(id => id < message.id).forEach(id => questionOpen(message.botId, id, false));
    else if (message.role === 'bot' && message.card) {
      const open = openCard(message.card);
      if (message.card.approvalId != null) approvalOpen(message.botId, message.card.approvalId, open); else questionOpen(message.botId, message.id, open);
      if (open) done.delete(message.botId);
    }
    schedule();
  } else if (value.type === 'groupMessage' && value.message) {
    const message = value.message, key = keyOf('group', message.groupId);
    touch(key);
    if (message.sender != null) heard(message.sender, message);
    if (message.cardAnswer) takenBack('group', message.groupId, message);
    // A status answer is not the news of the chat. The same number again is the newest bubble, changed.
    else if (message.kind !== 'status_answer' && message.kind !== 'status_ask' && message.id >= (newest.get(key) || 0)) {
      last.set(key, time(message.at) || Date.now());
      previews.set(key, groupPreview(message));
      seen(key, message.id);
    }
    if (!isCurrent(key) && message.sender != null && !message.cardAnswer) groupUnread.add(message.groupId); // sender null is the user
    schedule();
  } else if (value.type === 'status' && value.botId) {
    const id = value.botId;
    if (value.working) {
      if (!running.has(id)) { running.add(id); landed.delete(id); stopped.delete(id); }
      whatWorking.add(id);
      done.delete(id);
    } else finished(id);
    schedule();
  } else if (value.type === 'approval' && value.approval?.botId) {
    touch(keyOf('bot', value.approval.botId));
    const open = value.approval.status === 'pending';
    approvalOpen(value.approval.botId, value.approval.id, open);
    schedule();
  } else if (value.type === 'messagesCleared') {
    const key = keyOf(value.chatType, value.chatId);
    touch(key);
    previews.delete(key);
    newest.delete(key);
    if (value.chatType === 'bot') { needs.delete(value.chatId); asks.delete(value.chatId); markOpenCards(value.chatId, value.kept || []); } else groupUnread.delete(value.chatId);
    schedule();
  }
}

/** Shows `patch` at once and saves it. When the server refuses it (the api call says why), the sidebar shows the old
 *  state again: each field goes back unless something newer (a settings event, another change) replaced it meanwhile. */
async function saveShown(patch, quiet) {
  const before = store.get();
  store.set(patch);
  try {
    await saveSettings(patch, quiet);
    return true;
  } catch {
    const now = store.get(), undo = {};
    for (const field of Object.keys(patch)) if (now[field] === patch[field]) undo[field] = before[field];
    if (Object.keys(undo).length) store.set(undo);
    return false;
  }
}

function togglePin(key) {
  const main = store.get().bots.find(bot => bot.primary);
  const now = store.get().pins ?? (main ? [keyOf('bot', main.id)] : []);
  const pins = now.includes(key) ? now.filter(item => item !== key) : [...now, key];
  saveShown({ pins }, true);
}

/** Archives a chat (it leaves the pins, too) or brings it back. The mark is the time of its newest message, so a newer one
 *  restores it. A save the server refuses puts the chat (and its pin) back where it was; the api call says why. */
async function setArchived(key, archive) {
  const state = store.get(), entry = entries().all.find(item => item.key === key);
  if (!entry) return;
  const newest = Math.max(lastAt(entry), time((entry.bot || entry.group).lastMessageAt));
  const archived = withArchive(state.archived, key, archive, newest);
  const patch = { archived };
  if (archive) {
    const main = state.bots.find(bot => bot.primary);
    const pins = state.pins ?? (main ? [keyOf('bot', main.id)] : []);
    if (pins.includes(key)) { patch.pins = pins.filter(item => item !== key); }
  }
  if (!await saveShown(patch)) return;
  // The server drops a mark that a message newer than it already outgrew (one that came while the save was on its way):
  // the new message brought the chat back, so it keeps its pin too (unless the pins changed meanwhile).
  if (archive && !entries().archived.some(item => item.key === key)) {
    if (patch.pins && JSON.stringify(store.get().pins) === JSON.stringify(patch.pins)) saveShown({ pins: state.pins }, true);
    return;
  }
  toast(archive ? t(`${entry.name} archiviert`, `${entry.name} archived`) : t(`${entry.name} ist wieder in der Seitenleiste`, `${entry.name} is back in the sidebar`));
}

/** The list of archived chats: picking one restores and opens it. */
function openArchiveMenu(anchor) {
  const { archived } = entries();
  if (!archived.length) return;
  openMenu('sbArchiveMenu', anchor, [{
    type: 'section', title: t('Wiederherstellen', 'Restore'),
    items: archived.map(entry => ({ id: entry.key, icon: figure(entry, 16), label: entry.name, description: t('Zurück in die Seitenleiste und öffnen', 'Back into the sidebar and open') })),
  }], t('Archivierte Chats', 'Archived chats'), key => {
    const entry = entries().all.find(item => item.key === key);
    if (!entry) return;
    setArchived(key, false);
    selectChat(entry.type, entry.id);
  });
}

// "+ Neu" uses the shared context menu.
let sideMenu = null; // { id, menu }
function openMenu(id, anchor, items, label, onAction, { placement = 'bottom start', className = 'sb-menu', offset = 8 } = {}) {
  const again = sideMenu?.id === id && sideMenu.menu.open;
  sideMenu?.menu.close();
  sideMenu = null;
  if (again) return; // a second press on the opener closes it
  const mini = document.body.classList.contains('mini');
  const menu = openContextMenu(anchor, {
    items, label, placement: mini ? `right ${placement.startsWith('top') ? 'end' : 'start'}` : placement, offset: mini ? 8 : offset,
    onMenuOpen: (el, parent) => { el.classList.add(...className.split(' ')); if (!parent) el.id = id; mountAll(el); }, // a submenu has no id of its own
    onAction: key => { sideMenu = null; onAction(key); },
    onClose: () => { menu.el.removeAttribute('id'); if (sideMenu?.menu === menu) sideMenu = null; }, // the fading copy gives its id up at once
  });
  sideMenu = { id, menu };
}

function openNewMenu(anchor) {
  openMenu('sbNewMenu', anchor, [
    { id: 'bot', icon: 'bot', label: t('Neuer Orbi', 'New Orbi') },
    { id: 'group', icon: 'users', label: t('Neue Gruppe', 'New group') },
    { id: 'routine', icon: 'clock', label: t('Neue Routine', 'New routine') },
    { id: 'skill', icon: 'book', label: t('Neuer Skill', 'New skill') },
    { id: 'category', icon: 'bookmark', label: t('Neue Kategorie', 'New category') },
  ], t('Neu', 'New'), kind => {
    if (kind === 'category') nameCategory();
    else if (kind === 'bot') openEditor(null);
    else if (kind === 'group') openGroupEditor();
    else hand('orbit:new', { kind });
  });
}

// The menu above the name: how much was done this week, what is new, the settings and the ways to more, the profile; in the Mac app also signing out of this server.
const MORE = [
  ['suchen', 'search', t('Suchen', 'Search')], ['knowledge', 'book', t('Wissen', 'Knowledge')], ['skills', 'list', 'Skills'],
  ['security', 'shield', t('Freigaben', 'Approvals')], ['vault', 'lock', t('Tresor', 'Vault')],
];
const WEEK_MS = 7 * 24 * 60 * 60 * 1000;
let weekRuns = null; // the tasks of the last seven days, as last heard from the server
const weekText = () => (weekRuns == null ? '' : t(`${weekRuns} ${weekRuns === 1 ? 'Aufgabe' : 'Aufgaben'}`, `${weekRuns} ${weekRuns === 1 ? 'task' : 'tasks'}`));
/** Asks for the number while the menu is already open: it comes in at the end of its row. */
async function loadWeek() {
  try { weekRuns = ((await api(`usage?runs=false&from=${Date.now() - WEEK_MS}&to=${Date.now()}`, 'GET', undefined, true)).providers || []).reduce((sum, provider) => sum + provider.runs, 0); } catch { return; }
  const end = document.querySelector('#sbProfileMenu [data-key="usage"] [data-slot="value"]');
  if (end) end.textContent = weekText();
}
const updateWaits = () => ['ready', 'move'].includes(appUpdates()?.state);
/** A newer version of the Mac app: a ring while it loads, then the blue button that asks before the restart; a grey one
 *  with a warning sign while the last load has failed. */
function paintUpdate() {
  const button = $('#sbUpdate'), update = appUpdates(), waits = updateWaits();
  const loads = ['downloading', 'preparing'].includes(update?.state), failed = update?.state === 'error';
  const searching = failed && isLooking(); // trying again: the old failure turns until the answer is there
  button.hidden = !waits && !loads && !failed;
  if (button.hidden) return;
  button.classList.toggle('ready', waits);
  button.classList.toggle('failed', failed && !searching);
  button.classList.toggle('turning', searching || update.state === 'preparing');
  button.title = searching ? t('Suche …', 'Looking …') : failed ? t('Update gescheitert', 'Update failed') : updateLabel(update);
  button.setAttribute('aria-label', waits ? t('Update: Eine neue Version ist verfügbar', 'Update: a new version is available') : button.title);
  const look = waits ? 'ready' : failed && !searching ? 'failed' : 'ring';
  if (button.dataset.look !== look) {
    button.dataset.look = look;
    button.innerHTML = waits ? `${svg('cloudDownload', 18)}<span>Update</span>` : look === 'failed' ? svg('alert', 18) : '<svg viewBox="0 0 30 30" aria-hidden="true"><circle cx="15" cy="15" r="13"/><circle class="done" cx="15" cy="15" r="13" pathLength="100"/></svg>';
  }
  button.querySelector('.done')?.setAttribute('stroke-dasharray', `${update.state === 'preparing' || searching ? 25 : Math.max(2, update.percent)} 100`);
}

function openProfileMenu(anchor) {
  openMenu('sbProfileMenu', anchor, [
    ...(updateWaits() ? [{ id: 'update', icon: 'cloudDownload', label: t('Neues Update verfügbar', 'New update available') }, { type: 'separator' }] : []),
    { id: 'usage', icon: 'dial', label: t('Nutzung', 'Usage'), value: weekText() || '\u2007', description: t('Aufgaben der letzten 7 Tage', 'Tasks of the last 7 days') },
    { id: 'new', icon: 'upCircle', label: t(`Neu in ${RELEASE.version}`, `New in ${RELEASE.version}`) },
    { type: 'separator' },
    { id: 'general', icon: 'gear', label: t('Einstellungen', 'Settings') },
    { id: 'more', icon: 'dotsThin', label: t('Mehr', 'More'), items: MORE.map(([id, icon, label]) => ({ id, icon, label })) },
    { type: 'separator' },
    { id: 'profile', icon: 'person', label: t('Profil bearbeiten', 'Edit profile') },
    ...(hasNative() ? [{ id: 'leave', icon: 'leave', label: t('Abmelden', 'Sign out') }] : []), // a browser keeps its login itself
  ], t('Profil und Einstellungen', 'Profile and settings'), key => {
    if (key === 'update') openUpdate(); else if (key === 'leave') hand('orbit:change-server', { signOut: true }); else if (key === 'new') openWhatsNew(); else openSettings(key);
  }, { placement: 'top start', className: 'sb-menu sb-me', offset: 4 });
  if (sideMenu?.id === 'sbProfileMenu') loadWeek();
}

// Window bar (Figma "Fensterleiste", 01_01): the pill sits flush in the sidebar card's top-left corner and keeps its own full outline with the traffic-light slot, sidebar toggle, search and new; collapsed it becomes
// the rail's head with the controls stacked. In the Mac app the native traffic lights sit in the slot
// (tauri.conf.json trafficLightPosition); a browser shows three neutral grey dots there.
function buildWindowBar() {
  if ($('#windowBar')) return;
  if (hasNative()) document.documentElement.classList.add('mac-app');
  const bar = document.createElement('div');
  bar.className = 'window-bar';
  bar.id = 'windowBar';
  bar.setAttribute('data-tauri-drag-region', '');
  bar.innerHTML = `
    <span class="fl-light" data-tauri-drag-region aria-hidden="true"><i></i><i></i><i></i></span>
    <span class="fl-divider a" aria-hidden="true"></span>
    <button id="toggleSide" aria-label="${t('Seitenleiste ein-/ausblenden', 'Show or hide sidebar')}" title="${t('Seitenleiste ein-/ausblenden', 'Show or hide sidebar')} (${MOD}B)">${svg('panel', 16)}</button>
    <span class="fl-divider b" aria-hidden="true"></span>
    <span class="fl-actions">
      <button id="openSearch" title="${t('Suchen', 'Search')} (${MOD}K)" aria-label="${t('Suchen', 'Search')}">${svg('search', 16)}</button>
      <button id="sbNew" title="${t('Neu: Orbi, Gruppe, Routine oder Skill', 'New: Orbi, group, routine or skill')} (${MOD}N: ${t('neuer Orbi', 'new Orbi')})" aria-label="${t('Neu: Orbi, Gruppe, Routine oder Skill', 'New: Orbi, group, routine or skill')}" aria-haspopup="menu" aria-expanded="false">${svg('plus', 16)}</button>
    </span>`;
  // First in the page, before .app: Tab reaches these buttons first, where the eye finds them (top left), not after the
  // whole app (CSS places the bar; the DOM order is the Tab order, WCAG 2.4.3).
  document.body.prepend(bar);
}

function build() {
  const side = $('#sidebar');
  if (!side || side.querySelector('#sbList')) return;
  side.setAttribute('aria-label', 'Chats');
  side.innerHTML = `
    <span class="sb-bg" data-flip="bg" aria-hidden="true"></span>
    <span class="sb-select" id="sbSelect" aria-hidden="true"></span>
    <div class="sb-top" data-tauri-drag-region></div>
    <div class="sb-pins" id="sbPins" hidden></div>
    <div class="sb-sep" role="separator"></div>
    <div class="sb-scroll">
      <div class="sb-list" id="sbList"></div>
      <button type="button" class="sb-archive" id="sbArchive" title="${t('Archivierte Chats', 'Archived chats')}" aria-haspopup="menu" hidden><span class="sb-fig">${svg('folder', 16)}</span><span class="sb-txt"><b>${t('Archiviert', 'Archived')}</b><small></small></span></button>
      <p class="sb-empty" id="sbEmpty" hidden>${t('Mit + legst du deinen<br>ersten Orbi an.', 'Use + to create<br>your first Orbi.')}</p>
    </div>
    <div class="sb-foot">
      <button type="button" class="sb-profile" id="sbProfile" aria-label="${t('Profil und Einstellungen', 'Profile and settings')}" aria-haspopup="menu" aria-expanded="false"><span class="sb-avatar" id="sbProfileAvatar" data-flip="profile" aria-hidden="true">${avatar('?', false, {})}</span><span class="sb-profile-name" id="sbProfileName"></span></button>
      <button type="button" class="sb-plugins" id="sbPlugins" data-flip="plugins" title="${t('Plugins verbinden', 'Connect plugins')}" aria-label="${t('Plugins verbinden', 'Connect plugins')}">${svg('pluginsAdd', 16)}</button>
      <button type="button" class="sb-update" id="sbUpdate" hidden></button>
    </div>`;
  buildWindowBar();
  // The opener clicks stop propagation so the global outside-click handler keeps the menu open.
  $('#toggleSide').addEventListener('click', toggleSide);
  $('#sbNew').addEventListener('click', event => { event.stopPropagation(); openNewMenu(event.currentTarget); });
  $('#sbProfile').addEventListener('click', event => { event.stopPropagation(); openProfileMenu(event.currentTarget); });
  $('#sbArchive').addEventListener('click', event => { event.stopPropagation(); openArchiveMenu(event.currentTarget); });
  $('#sbPlugins').addEventListener('click', () => openSettings('providers', 'plugins'));
  $('#sbUpdate').addEventListener('click', () => openUpdate()); // while it loads, the card shows how far it is
  onAppUpdates(paintUpdate);
  setMainFigure(size => { const main = store.get().bots.find(bot => bot.primary); return main ? orbOf(main, size) : ''; });
  startAppUpdates();
}

function init() {
  build();
  // The highlight follows the list when it scrolls and the card when it changes size (window, sidebar glide).
  let follow = 0;
  const refollow = () => { if (!follow) follow = requestAnimationFrame(() => { follow = 0; placeSelect(true); }); };
  $('#sbList').addEventListener('pointerdown', startDrag);
  $('#sidebar').querySelector('.sb-scroll').addEventListener('scroll', refollow, { passive: true });
  new ResizeObserver(refollow).observe($('#sidebar'));
  store.subscribe((state, previous) => {
    if (state.current !== previous.current || state.currentType !== previous.currentType) {
      if (state.currentType === 'group' && state.current) groupUnread.delete(state.current.id);
    }
    [...state.bots.map(bot => ({ type: 'bot', key: keyOf('bot', bot.id), id: bot.id })),
      ...state.groups.map(group => ({ type: 'group', key: keyOf('group', group.id), id: group.id }))].forEach(loadLast);
    schedule();
  });
  nav.subscribe((state, previous) => {
    if (state.sidebarCollapsed !== previous.sidebarCollapsed) { noFlip = true; tiles.forEach(el => { el.querySelector('.sb-fig').dataset.look = ''; }); rows.forEach(el => { el.querySelector('.sb-fig').dataset.look = ''; }); render(); }
  });
  document.addEventListener('keydown', event => {
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'b' && !document.querySelector('.ob')) { event.preventDefault(); toggleSide(); }
  });
  $('#mobileScrim')?.addEventListener('click', () => document.body.classList.remove('nav-open'));
  onServerEvent(onEvent);
  window.addEventListener('orbit:run-stopped', event => { if (event.detail?.botId) stopped[event.detail.failed ? 'delete' : 'add'](event.detail.botId); });
  // How the last thing was chosen: a chat picked by keyboard (⌘1–9, the search) takes the highlight there at once.
  addEventListener('keydown', () => { typed = true; }, true);
  addEventListener('pointerdown', () => { typed = false; }, true);
  window.addEventListener('orbit:toggle-pin', event => { if (event.detail?.key) togglePin(event.detail.key); });
  window.addEventListener('orbit:archive', event => { if (event.detail?.key) setArchived(event.detail.key, event.detail.archive !== false); });
  window.addEventListener('orbit:theme', schedule);
  // The stream was down or lagged: previews, open-card marks and working state may be stale.
  window.addEventListener('orbit:resync', () => {
    loaded.clear(); needs.clear(); asks.clear(); whatWorking.clear(); running.clear(); landed.clear(); last.clear(); previews.clear(); roles.clear(); newest.clear();
    const state = store.get();
    [...state.bots.map(bot => ({ type: 'bot', key: keyOf('bot', bot.id), id: bot.id })),
      ...state.groups.map(group => ({ type: 'group', key: keyOf('group', group.id), id: group.id }))].forEach(loadLast);
    schedule();
  });
  render();
}

function toggleSide() {
  if (matchMedia('(max-width:760px)').matches) document.body.classList.toggle('nav-open');
  else nav.toggleSidebar();
}

init();
