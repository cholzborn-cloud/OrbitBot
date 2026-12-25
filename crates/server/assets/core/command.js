// HeroUI Pro Command (ADR 19): a command palette. Backdrop, centred dialog, search field
// (prefix, input, clear button, suffix), grouped commands with icons and shortcuts, separators,
// header, footer and an empty state. Focus stays in the field; arrows move a virtual focus
// (aria-activedescendant + data-focused), Enter runs the command, Escape clears then closes.
//
// Groups: [{ id?, heading?, items: [{ id, label, description?, icon?, shortcut?, keywords?,
//            textValue?, disabled?, html? (row markup instead of icon/label/shortcut) }] }
//          | { type: 'separator' }]   (a plain item array is one group without a heading)
import { closeButton, composing, esc, reducedMotion } from './ui.js';
import { svg } from './icons.js';
import { t } from './i18n.js';
import { isKeyboardModality } from './popover.js';

let uid = 0;
const icon = value => (!value ? '' : String(value).includes('<') ? value : svg(value, 16));
const kbd = value => (!value ? '' : `<kbd class="kbd" data-slot="keyboard">${esc(value)}</kbd>`);
const textOf = item => item.textValue || [item.label, item.description, ...(item.keywords || [])].filter(Boolean).join(' ');
/** HeroUI's default: case-insensitive "contains". */
export const containsFilter = (text, input) => text.toLocaleLowerCase().includes(input.trim().toLocaleLowerCase());
/** Every space-separated term must appear (the "Multiple Search Terms" example). */
export const termsFilter = (text, input) => { const hay = text.toLocaleLowerCase(); return input.toLocaleLowerCase().split(/\s+/).filter(Boolean).every(term => hay.includes(term)); };

const normalize = groups => (Array.isArray(groups) && groups.length && !groups.some(group => group.items || group.type === 'separator') ? [{ items: groups }] : groups || []);
const slot = (value, className, name) => {
  if (value === undefined || value === null || value === false) return '';
  return `<div class="${className}" data-slot="${name}">${value instanceof Node ? '' : value}</div>`;
};

function itemHtml(item, id) {
  const body = item.html ?? `${icon(item.icon)}${item.description
    ? `<span class="command__item-content"><span data-slot="label">${esc(item.label)}</span><span data-slot="description">${esc(item.description)}</span></span>`
    : `<span data-slot="label">${esc(item.label)}</span>`}${kbd(item.shortcut)}`;
  return `<div class="command__item" role="menuitem" id="${id}" data-key="${esc(item.id)}" data-slot="command-item"${item.disabled ? ' aria-disabled="true" data-disabled="true"' : ''}>${body}</div>`;
}

/** The list markup for the given groups and query (no filtering when `filter` is false). */
export function commandListHtml(groups, { query = '', filter = containsFilter, empty = t('Keine Ergebnisse.', 'No results found.'), prefix = `cmd${++uid}` } = {}) {
  const searching = !!query.trim() && typeof filter === 'function';
  let html = '', count = 0, index = 0;
  for (const group of normalize(groups)) {
    if (group.type === 'separator') { if (!query.trim()) html += '<div class="command__separator" role="separator" data-slot="command-separator"></div>'; continue; }
    const items = (group.items || []).filter(item => !searching || filter(textOf(item), query));
    if (!items.length) continue;
    count += items.length;
    const head = group.heading ? `<div class="command__group-heading" id="${prefix}-h${index}" role="presentation" data-slot="command-group-heading">${esc(group.heading)}</div>` : '';
    html += `<section class="command__group" role="group"${group.heading ? ` aria-labelledby="${prefix}-h${index}"` : ''} data-slot="command-group">${head}${items.map((item, i) => itemHtml(item, `${prefix}-${index}-${i}`)).join('')}</section>`;
    index++;
  }
  if (!count) html = `<div class="command__empty" data-slot="command-empty">${typeof empty === 'function' ? empty(query) : esc(empty)}</div>`;
  return html;
}

/**
 * Creates a command palette. Options: groups (or items), placeholder, size ('sm' | 'md' | 'lg'),
 * backdrop ('opaque' | 'blur' | 'transparent'), dismissable (true), header, footer, prefix
 * (default search icon, false for none), suffix, clearButton (true), filter (fn, or false when
 * the caller filters in onInputChange and calls setGroups), inputValue (the query on every open),
 * defaultInputValue (the query on the first open only), empty (text or
 * (query) => html), label, hotkey ('mod+k' | null), closeOnAction (true), inline (render the
 * dialog in place, always open), onAction(id, item) (an item with `keepOpen` leaves it open), onInputChange(value), onOpenChange(open),
 * onFocusChange(item).
 * Returns { el, dialog, input, list, open(), close(), toggle(), isOpen(), setGroups(groups),
 * setInputValue(value), focusItem(id), destroy() }.
 */
export function createCommand(options = {}) {
  const {
    placeholder = t('Befehle suchen …', 'Search commands...'), size = 'md', backdrop = 'opaque', dismissable = true, filter = containsFilter,
    clearButton = true, label = t('Befehlspalette', 'Command palette'), hotkey = null, closeOnAction = true, inline = false,
  } = options;
  let groups = options.groups || options.items || [];
  let query = options.inputValue ?? options.defaultInputValue ?? '';
  let open = inline, activeId = null, returnFocus = null;
  const prefix = `cmd${++uid}`;

  const dialog = document.createElement('section');
  dialog.className = `command__dialog command__dialog--${size}`;
  dialog.setAttribute('role', 'dialog');
  dialog.tabIndex = -1; // a click on the header or footer focuses the dialog, so Escape still reaches onKey
  dialog.setAttribute('aria-label', label);
  if (!inline) dialog.setAttribute('aria-modal', 'true');
  dialog.dataset.slot = 'command-dialog';
  const prefixHtml = options.prefix === false ? '' : slot(options.prefix ?? svg('search', 16), 'command__input-group-prefix', 'command-input-group-prefix');
  dialog.innerHTML = `${slot(options.header, 'command__header', 'command-header')}
    <div class="command__input-group" data-slot="command-input-group" data-empty="${!query}">${prefixHtml}<input type="search" data-slot="command-input-group-input" class="command__input-group-input" role="combobox" aria-autocomplete="list" aria-expanded="true" aria-controls="${prefix}-list" autocomplete="off" autocorrect="off" spellcheck="false" placeholder="${esc(placeholder)}" aria-label="${esc(placeholder)}">${clearButton ? `${closeButton({ label: t('Suche leeren', 'Clear search'), className: 'command__input-group-clear-button', attrs: 'data-slot="command-input-group-clear-button" tabindex="-1"', small: true })}` : ''}${slot(options.suffix, 'command__input-group-suffix', 'command-input-group-suffix')}</div>
    <div class="command__list" id="${prefix}-list" role="menu" aria-label="${esc(label)}" data-slot="command-list"></div>
    ${slot(options.footer, 'command__footer', 'command-footer')}`;
  for (const [key, cls] of [['header', 'command__header'], ['footer', 'command__footer'], ['suffix', 'command__input-group-suffix'], ['prefix', 'command__input-group-prefix']]) {
    if (options[key] instanceof Node) dialog.querySelector(`.${cls}`).append(options[key]);
  }
  const group = dialog.querySelector('.command__input-group');
  const input = dialog.querySelector('input');
  const list = dialog.querySelector('.command__list');
  const clear = dialog.querySelector('.command__input-group-clear-button');
  input.value = query;

  let el = dialog, container = null;
  if (!inline) {
    el = document.createElement('div');
    el.className = `command__backdrop command__backdrop--${backdrop}`;
    el.dataset.slot = 'command-backdrop';
    container = document.createElement('div');
    container.className = 'command__container';
    container.dataset.slot = 'command-container';
    container.append(dialog);
    el.append(container);
  }

  const rows = () => [...list.querySelectorAll('.command__item')];
  const enabled = () => rows().filter(row => row.dataset.disabled !== 'true');
  const itemOf = row => normalize(groups).flatMap(g => g.items || []).find(item => String(item.id) === row?.dataset.key);

  function setActive(row, keyboard = false) {
    for (const other of list.querySelectorAll('[data-focused]')) { other.removeAttribute('data-focused'); other.removeAttribute('data-focus-visible'); }
    activeId = row ? row.dataset.key : null;
    if (!row) { input.removeAttribute('aria-activedescendant'); options.onFocusChange?.(null); return; }
    row.dataset.focused = 'true';
    if (keyboard) row.dataset.focusVisible = 'true';
    input.setAttribute('aria-activedescendant', row.id);
    if (keyboard) row.scrollIntoView?.({ block: 'nearest' });
    options.onFocusChange?.(itemOf(row));
  }

  function render(autoFocusFirst = false) {
    const before = open && !inline && !reducedMotion() ? dialog.offsetHeight : 0;
    list.innerHTML = commandListHtml(groups, { query, filter, empty: options.empty, prefix });
    group.dataset.empty = String(!query);
    const keep = activeId !== null && enabled().find(row => row.dataset.key === activeId);
    setActive(autoFocusFirst === 'first' ? enabled()[0] || null : keep || (autoFocusFirst && query ? enabled()[0] : null), false);
    if (before) { // the dialog glides to its new height
      const after = dialog.offsetHeight;
      if (after !== before) dialog.animate([{ height: `${before}px` }, { height: `${after}px` }], { duration: 200, easing: 'cubic-bezier(.16, 1, .3, 1)' });
    }
  }

  function run(row, event) {
    if (!row || row.dataset.disabled === 'true') return;
    const item = itemOf(row);
    options.onAction?.(item?.id ?? row.dataset.key, item, event);
    if (closeOnAction && !inline && !item?.keepOpen) close();
  }

  const onKey = event => {
    if (composing(event)) return;
    const list_ = enabled();
    const index = list_.findIndex(row => row.dataset.key === activeId);
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      if (!list_.length) return;
      const next = event.key === 'ArrowDown' ? (index < 0 ? 0 : Math.min(list_.length - 1, index + 1)) : (index < 0 ? list_.length - 1 : Math.max(0, index - 1));
      setActive(list_[next], true);
    } else if (event.key === 'Enter') {
      if (index < 0) return;
      event.preventDefault();
      run(list_[index], event);
    } else if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      if (input.value) setInputValue('', true); else if (!inline) close();
    } else if (event.key === 'Tab' && !inline) { // keep focus inside the dialog
      const focusables = [...dialog.querySelectorAll('input, button:not([tabindex="-1"]), [href], [tabindex="0"]')].filter(node => !node.disabled);
      const at = focusables.indexOf(document.activeElement);
      if (focusables.length <= 1 || (event.shiftKey ? at <= 0 : at === focusables.length - 1)) { event.preventDefault(); focusables[event.shiftKey ? focusables.length - 1 : 0]?.focus(); }
    }
  };
  dialog.addEventListener('keydown', onKey);
  input.addEventListener('input', () => { query = input.value; options.onInputChange?.(query); render('first'); });
  clear?.addEventListener('click', () => { setInputValue('', true); input.focus(); });

  // Pointer: hover moves the virtual focus, press shows data-pressed, click runs the command.
  list.addEventListener('pointermove', event => {
    const row = event.target.closest('.command__item');
    if (row && row.dataset.disabled !== 'true' && row.dataset.key !== activeId) setActive(row);
  });
  list.addEventListener('pointerover', event => { const row = event.target.closest('.command__item'); if (row && event.pointerType === 'mouse') row.dataset.hovered = 'true'; });
  list.addEventListener('pointerout', event => { const row = event.target.closest('.command__item'); if (row && !row.contains(event.relatedTarget)) { row.removeAttribute('data-hovered'); row.removeAttribute('data-pressed'); } });
  list.addEventListener('pointerdown', event => { const row = event.target.closest('.command__item'); if (row && row.dataset.disabled !== 'true') { row.dataset.pressed = 'true'; event.preventDefault(); input.focus({ preventScroll: true }); } });
  list.addEventListener('pointerup', event => event.target.closest('.command__item')?.removeAttribute('data-pressed'));
  list.addEventListener('click', event => run(event.target.closest('.command__item'), event));
  el.addEventListener('pointerdown', event => { if (!inline && dismissable && (event.target === el || event.target === container)) close(); });

  // The exit that is still running: opening again in it (⌘K ⌘K ⌘K) cancels it, or its end would remove the open palette.
  let cancelExit = null;
  function animate(node, done) {
    if (reducedMotion()) { done(); return; }
    node.dataset.exiting = 'true';
    let finished = false;
    const end = () => { if (finished) return; finished = true; cancelExit = null; delete node.dataset.exiting; done(); };
    node.addEventListener('animationend', end, { once: true });
    const timer = setTimeout(end, 200);
    cancelExit = () => { finished = true; cancelExit = null; clearTimeout(timer); node.removeEventListener('animationend', end); delete node.dataset.exiting; };
  }

  // --visual-viewport-height: the backdrop and container shrink above an on-screen keyboard.
  const viewport = typeof visualViewport === 'object' ? visualViewport : null;
  const fitViewport = () => { if (viewport) el.style.setProperty('--visual-viewport-height', `${viewport.height}px`); };

  function show() {
    if (open) return;
    open = true;
    if (cancelExit) { cancelExit(); delete container.dataset.exiting; }
    returnFocus = document.activeElement;
    fitViewport();
    viewport?.addEventListener('resize', fitViewport);
    document.body.append(el);
    if (!reducedMotion()) {
      for (const node of [el, container]) { node.dataset.entering = 'true'; node.addEventListener('animationend', () => delete node.dataset.entering, { once: true }); }
    }
    render(false);
    input.focus({ preventScroll: true });
    options.onOpenChange?.(true);
  }
  function close() {
    if (!open || inline) return;
    open = false;
    viewport?.removeEventListener('resize', fitViewport);
    for (const node of [el, container]) delete node.dataset.entering;
    container.dataset.exiting = 'true';
    animate(el, () => { el.remove(); delete container.dataset.exiting; });
    query = options.inputValue ?? '';
    input.value = query;
    activeId = null;
    if (returnFocus?.isConnected) returnFocus.focus?.({ preventScroll: true });
    options.onOpenChange?.(false);
  }
  function setInputValue(value, user = false) {
    query = String(value ?? '');
    input.value = query;
    if (user) options.onInputChange?.(query);
    render(query ? 'first' : false);
  }

  const onHotkey = event => {
    const [mod, key] = String(hotkey).toLowerCase().split('+');
    if (mod === 'mod' && (event.metaKey || event.ctrlKey) && event.key.toLowerCase() === key) { event.preventDefault(); if (open) close(); else show(); }
  };
  if (hotkey) addEventListener('keydown', onHotkey);
  if (inline) render(false);

  return {
    el, dialog, input, list,
    open: show, close,
    toggle: () => (open ? close() : show()),
    isOpen: () => open,
    setGroups(next) { groups = next || []; render(!!query); },
    setInputValue,
    focusItem(id) { setActive(enabled().find(row => row.dataset.key === String(id)) || null, isKeyboardModality()); },
    destroy() { viewport?.removeEventListener('resize', fitViewport); if (hotkey) removeEventListener('keydown', onHotkey); dialog.removeEventListener('keydown', onKey); el.remove(); open = false; },
  };
}
