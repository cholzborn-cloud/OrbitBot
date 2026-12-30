// HeroUI Pro Context Menu (ADR 19): a menu at the pointer on right-click, or on long press for
// touch (iOS fires no `contextmenu`). Sections, single / multiple selection, nested submenus,
// disabled rows and shortcuts. It opens through core/popover.js, so it places, animates and
// closes like every other overlay; rows are the .menu-item of core/heroui.css.
//
// Items: { id, label, detail? (a quiet second line), description? (the row's tooltip), badge? (a small word beside the
//          label), value? (the current choice, quiet at the row's end), icon? (icons.js name or SVG markup), shortcut?,
//          danger?, disabled?, selected?, items? (a submenu) }
//        | { type: 'separator' } | { type: 'section', title?, selectionMode?, indicator?, items: [...] }
// indicator: 'checkmark' (default) or 'dot', HeroUI's two ItemIndicator types.
//
// The look is the model picker's (the maintainer's reference): 240 px, 16 px corners, 36 px rows, the check at the row's
// end, a submenu standing beside its menu like the picker's detail card. Without room on either side (a phone) the
// submenu lies over its menu with a row back on top.
import { esc } from './ui.js';
import { svg } from './icons.js';
import { t } from './i18n.js';
import { openPopover, listNavigation, isKeyboardModality } from './popover.js';

const LONG_PRESS_MS = 500;
const MOVE_TOLERANCE = 10;
const SUBMENU_DELAY = 120;
const SUBMENU_GAP = 8;  // as the model picker's detail card
const AIM_REST = 300;   // a pointer that rests this long on its way to the submenu means the row it rests on
const EDGE = 8;         // the free edge of the window, as in placePopover
let uid = 0;

const icon = value => (!value ? '' : String(value).includes('<') ? value : svg(value, 16));
const parsePlacement = (value = 'bottom start') => { const [placement = 'bottom', align = 'start'] = String(value).split(' '); return { placement, align }; };

function rowHtml(item, mode, selected, indicatorType = 'checkmark') {
  const role = item.items ? 'menuitem' : mode === 'single' ? 'menuitemradio' : mode === 'multiple' ? 'menuitemcheckbox' : 'menuitem';
  const on = mode !== 'none' && !item.items && selected.has(item.id);
  const attrs = [
    `class="menu-item${item.danger ? ' menu-item--danger' : ''}"`, `role="${role}"`, 'tabindex="-1"', 'data-slot="menu-item"',
    `data-key="${esc(item.id)}"`,
    role !== 'menuitem' ? `aria-checked="${on}" data-selection-mode="${mode}"` : '', on ? 'data-selected="true"' : '',
    item.disabled ? 'aria-disabled="true" data-disabled="true"' : '',
    item.items ? 'aria-haspopup="menu" aria-expanded="false" data-has-submenu="true"' : '',
    item.description ? `title="${esc(item.description)}"` : '',
  ].filter(Boolean).join(' ');
  const mark = indicatorType === 'dot' ? '<span class="menu-item__dot" data-slot="menu-item-indicator--dot"></span>' : svg('check', 10).replace('<svg', '<svg data-slot="menu-item-indicator--checkmark"');
  const indicator = mode !== 'none' && !item.items ? `<span class="menu-item__indicator" data-slot="menu-item-indicator" aria-hidden="true">${mark}</span>` : '';
  const label = `<span data-slot="label">${esc(item.label)}</span>`;
  const badge = item.badge ? `<span class="menu-item__badge" data-slot="badge">${esc(item.badge)}</span>` : '';
  const text = item.detail || badge
    ? `<span class="menu-item__content"><span class="menu-item__title">${label}${badge}</span>${item.detail ? `<span data-slot="description">${esc(item.detail)}</span>` : ''}</span>` : label;
  const end = item.shortcut ? `<span class="menu-item__end"><kbd class="kbd kbd--light" data-slot="keyboard">${esc(item.shortcut)}</kbd></span>`
    : item.value ? `<span class="menu-item__end menu-item__value" data-slot="value">${esc(item.value)}</span>` : '';
  const sub = item.items ? `<span class="menu-item__indicator menu-item__indicator--submenu" data-slot="submenu-indicator" aria-hidden="true">${svg('chevr', 14)}</span>` : '';
  return `<div ${attrs}>${icon(item.icon)}${text}${end}${indicator}${sub}</div>`;
}

function listHtml(items, mode, selected, indicator = 'checkmark') {
  return items.map(item => {
    if (item.type === 'separator') return '<div class="context-menu__separator" role="separator" data-slot="context-menu-separator"></div>';
    if (item.type === 'section') {
      const id = `cm-section-${++uid}`;
      const head = item.title ? `<div class="menu-section__header" id="${id}" role="presentation">${esc(item.title)}</div>` : '';
      return `<div class="menu-section" role="group"${item.title ? ` aria-labelledby="${id}"` : ''} data-slot="menu-section">${head}${listHtml(item.items || [], item.selectionMode || mode, selected, item.indicator || indicator)}</div>`;
    }
    return rowHtml(item, mode, selected, indicator);
  }).join('');
}

/** The menu markup (no popover), for places that build HTML with template strings. */
export function contextMenuHtml(items = [], { selectionMode = 'none', selectedKeys = [], label = '', indicator = 'checkmark' } = {}) {
  const selected = new Set([...selectedKeys, ...[...collect(items).values()].filter(({ item }) => item.selected).map(({ item }) => item.id)]);
  return `<div class="menu context-menu__menu" role="menu" tabindex="-1" data-slot="context-menu-menu"${label ? ` aria-label="${esc(label)}"` : ''}>${listHtml(items, selectionMode, selected, indicator)}</div>`;
}

/** Every item -> { item, mode, section } (sections may set their own selection mode). */
function collect(items, mode = 'none', section = null, out = new Map()) {
  for (const item of items) {
    if (item.type === 'section') collect(item.items || [], item.selectionMode || mode, item, out);
    else if (item.type !== 'separator') { out.set(String(item.id), { item, mode, section }); if (item.items) collect(item.items, 'none', item, out); }
  }
  return out;
}

let openRoot = null; // { anchor, close, update } of the open menu

/** A second press on a menu's button closes it: closes the menu open at `anchor` and returns true. Ask before opening. */
export function closeMenuAt(anchor) {
  if (!anchor || openRoot?.anchor !== anchor) return false;
  openRoot.close();
  return true;
}

/** The element the open menu hangs on; null when no menu is open or it opened at a point. */
export function openMenuAnchor() { return openRoot?.anchor instanceof Element ? openRoot.anchor : null; }

/**
 * A list that rebuilds its markup (innerHTML) while a menu is open on one of its buttons: puts the open menu's
 * button back in place of `fresh`, its rebuilt copy, with the copy's attributes and content (aria-expanded stays),
 * and places the menu at it again. So the menu stays open, aria-expanded stays true, Escape gives the focus back to
 * a button that is in the page, and a second press on it still closes the menu (closeMenuAt).
 * Returns a function that places the menu at the button once more (nothing once it closed), or null without an open menu:
 * the list calls it after its own late layout (scroll kept, cards measured), which only the list knows the end of.
 */
export function moveMenuAnchor(fresh) {
  const anchor = openMenuAnchor();
  if (!anchor || !(fresh instanceof Element)) return null;
  const root = openRoot, place = () => { if (openRoot === root) root.update(); };
  if (fresh === anchor) return place; // its row stayed: only the list around it moved
  for (const { name } of [...anchor.attributes]) if (name !== 'aria-expanded' && !fresh.hasAttribute(name)) anchor.removeAttribute(name);
  for (const { name, value } of [...fresh.attributes]) if (name !== 'aria-expanded') anchor.setAttribute(name, value);
  anchor.replaceChildren(...fresh.childNodes);
  fresh.replaceWith(anchor);
  place();
  return place;
}

/**
 * Opens a context menu at `anchor` (an element, or a point `{ x, y }` such as the pointer).
 * Options: items, selectionMode ('none' | 'single' | 'multiple'), selectedKeys, itemSelected
 * (true: also count items marked `selected`; false when selectedKeys is the whole truth),
 * indicator ('checkmark' | 'dot'), placement ('bottom start'), offset (8 from a button, as in the model picker; 2 from a pointer), label,
 * closeOnSelect (true; multiple selection always stays open), onAction(id, item),
 * onSelectionChange(keys, item), onClose(), focus ('menu' to skip initial item focus),
 * onMenuOpen(popoverEl, parentItem | null) for every menu level. Returns { el, close() }.
 */
export function openContextMenu(anchor, options = {}) {
  const { items = [], selectionMode = 'none', offset = anchor instanceof Element ? 8 : 2, label = t('Kontextmenü', 'Context menu'), onAction, onSelectionChange, onClose } = options;
  const all = collect(items, selectionMode);
  const fromItems = options.itemSelected === false ? [] : [...all.values()].filter(({ item }) => item.selected).map(({ item }) => item.id);
  const selected = new Set([...(options.selectedKeys || []), ...fromItems]);
  const returnFocus = document.activeElement;
  const menus = []; // [{ entry, nav, sub, timer }] root first
  let closed = false;

  function open(list, at, parentLevel = null, focusFirst = false) {
    const menu = document.createElement('div');
    menu.className = 'menu context-menu__menu';
    menu.setAttribute('role', 'menu');
    menu.tabIndex = -1;
    menu.dataset.slot = 'context-menu-menu';
    if (!parentLevel) menu.setAttribute('aria-label', label);
    menu.innerHTML = listHtml(list, parentLevel ? 'none' : selectionMode, selected, options.indicator);
    const level = { menu, parent: parentLevel, opener: parentLevel ? at : null, sub: null, timer: 0, rest: 0, over: false };
    const placement = parentLevel ? { placement: 'right', align: 'start', offset: SUBMENU_GAP } : { ...parsePlacement(options.placement), offset };
    level.entry = openPopover(menu, at, {
      ...placement, className: `context-menu__popover${parentLevel ? ' context-menu__popover--sub' : ''}`, role: '', keepOthers: !!parentLevel,
      onClose: () => {
        clearTimeout(level.timer); clearTimeout(level.rest);
        level.nav.destroy();
        menus.splice(menus.indexOf(level), 1);
        if (parentLevel) { parentLevel.sub = null; at.setAttribute?.('aria-expanded', 'false'); return; }
        finish();
      },
    });
    options.onMenuOpen?.(level.entry.el, parentLevel ? itemOf(at) : null); // the app may add a header or ids (root: null)
    place(level); // a header changes the size: place the menu again so it stays on screen
    menu.addEventListener('pointermove', event => onAim(level, event), true); // before listNavigation: a row only crossed on the way takes no focus
    menu.addEventListener('pointermove', event => onHover(level, event));
    level.nav = listNavigation(menu, { onAction: (row, event) => activate(level, row, event) });
    menu.addEventListener('keydown', event => onKey(level, event));
    if (parentLevel) level.entry.el.addEventListener('pointerenter', () => arrived(parentLevel));
    menus.push(level);
    if (focusFirst) enter(level); else menu.focus({ preventScroll: true });
    return level;
  }

  /**
   * Puts a menu where it belongs; a submenu beside its menu, like the model picker's detail card: right, else left, its
   * first row level with the row that opened it. A menu that opened upwards (the composer) has its submenus end level
   * with that row instead, so they grow away from what is below. Without room on either side it covers its menu.
   */
  function place(level) {
    const { entry, parent, opener } = level, el = entry.el;
    entry.update();
    if (!parent) return;
    const box = parent.entry.el.getBoundingClientRect(), row = opener.getBoundingClientRect();
    if (!level.over && el.offsetWidth > beside(box)) cover(level, box);
    const width = el.offsetWidth, height = el.offsetHeight, up = menus[0]?.entry.el.dataset.placement === 'top';
    let left, top;
    if (level.over) {
      left = box.left;
      top = up ? box.bottom - height : box.top;
      el.dataset.placement = 'over';
    } else {
      const right = box.right + SUBMENU_GAP + width <= innerWidth - EDGE;
      left = right ? box.right + SUBMENU_GAP : box.left - SUBMENU_GAP - width;
      el.dataset.placement = right ? 'right' : 'left';
      const pad = parseFloat(getComputedStyle(level.menu).paddingTop) || 0;
      top = up || row.top - pad + height > innerHeight - EDGE ? row.bottom + pad - height : row.top - pad;
    }
    el.style.left = `${Math.max(EDGE, Math.min(innerWidth - width - EDGE, left))}px`;
    el.style.top = `${Math.max(EDGE, Math.min(innerHeight - height - EDGE, top))}px`;
  }
  /** The keyboard goes in: the chosen row, else the first one (never the row back). */
  function enter(level) {
    level.nav.focusFirst(true);
    if (document.activeElement?.hasAttribute('data-back')) level.nav.focus(level.menu.querySelector('.menu-item:not([data-back], [data-disabled="true"])') || document.activeElement, true);
  }
  /** The room for a submenu on the wider side of a menu. */
  const beside = box => Math.max(innerWidth - EDGE - box.right, box.left - EDGE) - SUBMENU_GAP;
  /** Over its menu, at least as large as it, with a row back on top. */
  function cover(level, box) {
    level.over = true;
    const { el } = level.entry;
    el.style.minWidth = `${box.width}px`;
    el.style.minHeight = `${box.height}px`;
    const back = document.createElement('div');
    back.className = 'menu-item menu-item--back';
    back.setAttribute('role', 'menuitem');
    back.tabIndex = -1;
    back.dataset.back = '';
    back.innerHTML = `${svg('chevl', 16)}<span data-slot="label">${esc(itemOf(level.opener)?.label || '')}</span>`;
    back.setAttribute('aria-label', t(`Zurück aus ${itemOf(level.opener)?.label || 'dem Menü'}`, `Back from ${itemOf(level.opener)?.label || 'the menu'}`));
    level.menu.prepend(back);
  }

  const entryOf = row => all.get(row.dataset.key);
  const itemOf = row => entryOf(row)?.item;

  function openSub(level, row, keyboard) {
    clearTimeout(level.timer); // a click was faster than the hover: that one must not open it again after an Escape
    if (level.sub?.row === row) { if (keyboard) enter(level.sub.level); return; }
    delete level.entry.el.dataset.entering; // an immediate submenu measures the parent's real, unscaled box
    closeSub(level);
    const item = itemOf(row);
    if (!item?.items || row.dataset.disabled === 'true') return;
    row.setAttribute('aria-expanded', 'true');
    const child = open(item.items, row, level, keyboard);
    level.sub = { row, level: child };
    row.removeAttribute('data-focus-visible'); // the ring moves into the submenu; the row keeps its open highlight
  }
  const closeSub = level => { if (level.sub) { level.sub.level.entry.close(false); level.sub = null; } };

  function activate(level, row, event) {
    if (row.hasAttribute('data-back')) { back(level, event.type === 'keydown'); return; }
    const found = entryOf(row);
    if (!found || found.item.disabled) return;
    const { item, mode, section } = found;
    if (item.items) { openSub(level, row, event.type === 'keydown'); return; }
    if (mode === 'single') { // exclusive within the section the row is in
      for (const other of all.values()) if (other.mode === 'single' && other.section === section) selected.delete(other.item.id);
      selected.add(item.id);
    } else if (mode === 'multiple') { if (selected.has(item.id)) selected.delete(item.id); else selected.add(item.id); }
    if (mode !== 'none') {
      onSelectionChange?.([...selected], item);
      for (const r of level.menu.querySelectorAll('[aria-checked]')) {
        const on = selected.has(itemOf(r)?.id);
        r.setAttribute('aria-checked', String(on));
        if (on) r.dataset.selected = 'true'; else r.removeAttribute('data-selected');
      }
    }
    const closing = mode !== 'multiple' && options.closeOnSelect !== false;
    // The focus leaves the menu before the action: a dialog it opens gives the focus back to the opener, not to a row that is gone.
    if (closing && anchor instanceof HTMLElement && menus.some(entry => entry.menu.contains(document.activeElement))) anchor.focus({ preventScroll: true });
    onAction?.(item.id, item);
    if (closing) close();
  }
  function onKey(level, event) {
    const row = event.target.closest?.('.menu-item');
    const rtl = getComputedStyle(level.menu).direction === 'rtl';
    const inward = rtl ? 'ArrowLeft' : 'ArrowRight', outward = rtl ? 'ArrowRight' : 'ArrowLeft';
    if (event.key === inward && row?.dataset.hasSubmenu) { event.preventDefault(); openSub(level, row, true); }
    else if (event.key === outward && level.parent) {
      event.preventDefault();
      back(level, true);
    }
  }
  /** From a submenu to the row that opened it. */
  function back(level, keyboard) {
    level.entry.close(true);
    if (keyboard) level.opener.dataset.focusVisible = 'true';
  }

  // The way from a row to its submenu is often a diagonal over the rows between: while the pointer moves inside the
  // triangle from where it left the row to the submenu's near edge, those rows neither light up nor take over.
  function aims(level, { clientX: x, clientY: y }) {
    if (!level.sub || level.sub.level.over || !level.left) return false;
    const box = level.sub.level.entry.el.getBoundingClientRect(), right = box.left >= level.left.x;
    const near = right ? box.left : box.right, from = level.left.x + (right ? -6 : 6);
    const forward = right ? x >= level.at.x : x <= level.at.x, part = (x - from) / (near - from);
    if (!forward || part <= 0 || part > 1.05) return false;
    return y >= level.left.y + (box.top - EDGE - level.left.y) * part && y <= level.left.y + (box.bottom + EDGE - level.left.y) * part;
  }
  function onAim(level, event) {
    if (event.pointerType === 'touch') return;
    const aiming = aims(level, event), before = 'aiming' in level.menu.dataset;
    level.at = { x: event.clientX, y: event.clientY };
    if (level.sub && event.target.closest('.menu-item') === level.sub.row) level.left = level.at;
    if (!aiming) { settle(level); if (before) count(level); return; }
    event.stopImmediatePropagation();
    clearTimeout(level.timer); clearTimeout(level.rest);
    level.menu.dataset.aiming = '';
    level.rest = setTimeout(() => { settle(level); count(level); }, AIM_REST);
  }
  /** Not on the way (any more): the row under the pointer counts like any other. */
  function count(level) {
    const row = document.elementFromPoint(level.at.x, level.at.y)?.closest('.menu-item');
    if (row && level.menu.contains(row)) { level.nav.focus(row); hover(level, row); }
  }
  const settle = level => { clearTimeout(level.rest); level.menu.removeAttribute('data-aiming'); };
  /** The pointer is in the submenu: nothing the way there touched counts any more. */
  function arrived(level) {
    settle(level); clearTimeout(level.timer);
    level.hovered = level.sub?.row;
  }

  function onHover(level, event) {
    if (event.pointerType === 'touch') return; // a finger opens it with a tap
    const row = event.target.closest('.menu-item');
    if (row) hover(level, row);
  }
  function hover(level, row) {
    if (row === level.hovered) return;
    level.hovered = row;
    clearTimeout(level.timer);
    level.timer = setTimeout(() => {
      // Where the submenu would cover the menu it waits for a click: nothing may appear under a pointer that only passes.
      if (row.dataset.hasSubmenu && row.dataset.disabled !== 'true') { if (beside(level.entry.el.getBoundingClientRect()) >= 280) openSub(level, row, false); level.left = level.at; }
      else closeSub(level);
    }, SUBMENU_DELAY);
  }

  function finish() {
    if (closed) return;
    closed = true;
    if (openRoot?.close === close) openRoot = null;
    for (const level of [...menus]) level.entry.close(false);
    const active = document.activeElement;
    if (returnFocus?.isConnected && (!active || active === document.body || active.closest('.context-menu__popover'))) returnFocus.focus?.({ preventScroll: true });
    onClose?.();
  }
  function close() { if (!closed && menus[0]) menus[0].entry.close(false); }

  const root = open(items, anchor, null, options.focus !== 'menu' && isKeyboardModality());
  openRoot = { anchor, close, update: () => { for (const level of menus) place(level); } };
  return { el: root.entry.el, close, get open() { return !closed; } };
}

/**
 * Attaches a context menu to `trigger` (or creates the HeroUI trigger area from `content`).
 * Options: trigger | content, selector (delegate: only right-clicks on matching descendants),
 * items (array, or (target) => array), selectionMode, selectedKeys, placement, offset, disabled,
 * longPress ('touch' | 'all' | false), label, indicator, closeOnSelect, tabIndex (0 makes the
 * trigger focusable for Shift+F10 / Control+Enter), defaultOpen (opens at the trigger once it is in
 * the page), onAction(id, item, target), onSelectionChange(keys, item), onOpenChange(open, target).
 * The selection survives closing: reopening shows the last choice.
 * Returns { el, open(at?, target?), close(), isOpen(), setItems(items), setDisabled(on),
 * selectedKeys(), setSelectedKeys(keys), destroy() }.
 */
export function createContextMenu(options = {}) {
  let { items = [], disabled = false } = options;
  const { selector = '', longPress = 'touch' } = options;
  let el = options.trigger;
  if (!el) {
    el = document.createElement('div');
    el.className = 'context-menu__trigger';
    if (options.content instanceof Node) el.append(options.content); else el.innerHTML = options.content || '';
  }
  el.dataset.slot ||= 'context-menu-trigger';
  if (options.tabIndex !== undefined) el.tabIndex = options.tabIndex;
  let keys = null; // the selection after the first change; null = still options.selectedKeys + items
  const setDisabled = on => { disabled = !!on; if (disabled) el.dataset.disabled = 'true'; else el.removeAttribute('data-disabled'); };
  setDisabled(disabled);
  let current = null, suppressUntil = 0;

  const targetOf = event => (selector ? event.target.closest?.(selector) : el);
  function open(at, target = el, focus) {
    if (disabled) return null;
    current?.close();
    const list = typeof items === 'function' ? items(target) : items;
    if (!list?.length) return null;
    const menu = openContextMenu(at || target, {
      ...options, items: list, focus,
      ...(keys ? { selectedKeys: [...keys], itemSelected: false } : {}),
      onSelectionChange: (next, item) => { keys = new Set(next); options.onSelectionChange?.(next, item); },
      onAction: (id, item) => options.onAction?.(id, item, target),
      onClose: () => { if (current === menu) current = null; options.onOpenChange?.(false, target); },
    });
    current = menu;
    options.onOpenChange?.(true, target);
    return menu;
  }

  const onContext = event => {
    const target = targetOf(event);
    if (!target || !el.contains(target) || disabled) return;
    event.preventDefault();
    if (Date.now() < suppressUntil) return; // the long press already opened it
    open({ x: event.clientX, y: event.clientY }, target);
  };
  const onKey = event => {
    const target = targetOf(event);
    if (!target || event.target !== target) return;
    if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10') || (event.ctrlKey && event.key === 'Enter')) {
      event.preventDefault();
      open(target, target, 'first');
    }
  };
  let press = null;
  const cancelPress = () => { if (press) { clearTimeout(press.timer); press = null; } };
  const onDown = event => {
    if (!longPress || disabled || event.button > 0) return;
    if (longPress === 'touch' && event.pointerType === 'mouse') return;
    const target = targetOf(event);
    if (!target) return;
    const start = { x: event.clientX, y: event.clientY };
    press = { start, timer: setTimeout(() => { press = null; suppressUntil = Date.now() + 800; open(start, target); }, LONG_PRESS_MS) };
  };
  const onMove = event => { if (press && Math.hypot(event.clientX - press.start.x, event.clientY - press.start.y) > MOVE_TOLERANCE) cancelPress(); };
  const onClick = event => { if (Date.now() < suppressUntil) { event.preventDefault(); event.stopPropagation(); } };
  const listeners = { contextmenu: onContext, keydown: onKey, pointerdown: onDown, pointermove: onMove, pointerup: cancelPress, pointercancel: cancelPress, pointerleave: cancelPress };
  for (const [type, fn] of Object.entries(listeners)) el.addEventListener(type, fn);
  el.addEventListener('click', onClick, true);
  if (options.defaultOpen || options.open) {
    requestAnimationFrame(() => {
      if (!el.isConnected) return;
      const r = el.getBoundingClientRect();
      open({ x: r.left + r.width / 2, y: r.top + r.height / 2 });
    });
  }

  return {
    el,
    open,
    close: () => current?.close(),
    isOpen: () => !!current,
    setItems: next => { items = next; },
    setDisabled,
    selectedKeys: () => [...(keys || options.selectedKeys || [])],
    setSelectedKeys: next => { keys = new Set(next || []); },
    destroy() {
      current?.close(); cancelPress();
      for (const [type, fn] of Object.entries(listeners)) el.removeEventListener(type, fn);
      el.removeEventListener('click', onClick, true);
    },
  };
}
