// THE shared overlay of the rebuilt HeroUI components (ADR 19): a popover next to a trigger or a
// point, plus keyboard navigation for the menu / list box inside it. Cell Select, Inline Select,
// Model Selector, Context Menu, Command and Emoji Picker all open through here, so they place,
// animate (data-entering / data-exiting, core/heroui.css) and close the same way.
// React Aria parity: pressables get data-hovered, data-pressed and data-focus-visible.

const open = new Set();
// A frame showing a PDF is drawn by the Mac's own PDF view, which takes every mouse move over its area, also over a
// popover on top of it: the rows there never light up (pointer-events and clip-path do not help, only visibility).
// So a frame under an open popover is hidden until the last popover over it closes; it keeps its page and does not reload.
const covering = new Map(); // frame -> Set of the popover entries over it
function hideFramesUnder(entry) {
  const box = entry.el.getBoundingClientRect();
  for (const frame of document.querySelectorAll('iframe')) {
    if (entry.el.contains(frame)) continue;
    const r = frame.getBoundingClientRect();
    const over = r.width > 0 && r.height > 0 && r.left < box.right && r.right > box.left && r.top < box.bottom && r.bottom > box.top;
    const by = covering.get(frame);
    if (over) { if (by) by.add(entry); else { covering.set(frame, new Set([entry])); frame.dataset.underPopover = 'true'; } }
    else if (by?.delete(entry) && !by.size) showFrame(frame);
  }
}
function showFrame(frame) { covering.delete(frame); delete frame.dataset.underPopover; }
const releaseFrames = entry => { for (const [frame, by] of [...covering]) if (by.delete(entry) && !by.size) showFrame(frame); };
let keyboardModality = false;
// Whether what opens or closes now comes from a key: it then stands at once. A pointer that moves ends that (a submenu or a
// preview under a resting hand after typing must grow like any other), while the focus ring above waits for a press.
let byKey = false, pointerAt = '';
addEventListener('pointermove', event => {
  const at = `${event.clientX} ${event.clientY}`;
  if (at !== pointerAt) byKey = false; // a page moving under a resting pointer is no movement
  pointerAt = at;
}, { capture: true, passive: true });
addEventListener('keydown', event => {
  if (event.metaKey || event.ctrlKey) return;
  keyboardModality = byKey = true;
  document.documentElement.dataset.keyboardInput = '';
}, true);
addEventListener('pointerdown', () => {
  keyboardModality = byKey = false;
  delete document.documentElement.dataset.keyboardInput;
}, true);

/** Whether the last interaction was the keyboard (for data-focus-visible). */
export const isKeyboardModality = () => keyboardModality;

/** Mirrors hover, press and keyboard focus as React Aria data attributes on `element`. Returns a cleanup. */
export function pressStates(element) {
  const set = (name, on) => on ? element.setAttribute(`data-${name}`, 'true') : element.removeAttribute(`data-${name}`);
  const handlers = {
    pointerenter: event => { if (event.pointerType === 'mouse') set('hovered', true); },
    pointerleave: () => { set('hovered', false); set('pressed', false); },
    pointerdown: () => { set('pressed', true); set('focus-visible', false); },
    pointerup: () => set('pressed', false),
    pointercancel: () => set('pressed', false),
    keydown: event => { if (event.key === ' ' || event.key === 'Enter') set('pressed', true); },
    keyup: () => set('pressed', false),
    focus: () => set('focus-visible', keyboardModality),
    blur: () => { set('focus-visible', false); set('pressed', false); },
  };
  for (const [type, fn] of Object.entries(handlers)) element.addEventListener(type, fn);
  return () => { for (const [type, fn] of Object.entries(handlers)) element.removeEventListener(type, fn); };
}

const reduced = () => document.documentElement.dataset.motion === 'reduce'
  || (document.documentElement.dataset.motion !== 'allow' && matchMedia('(prefers-reduced-motion: reduce)').matches);

// A right-click menu (one opened at a point) closes with a second right-click wherever it lands, on the same spot, on
// another row or on itself, and nothing new opens. The press already closed it (the outside-press handler below), so
// whether one was open is noted before that handler runs: this listener is registered first.
let secondRightClick = false;
addEventListener('pointerdown', event => {
  secondRightClick = (event.button === 2 || (event.button === 0 && event.ctrlKey)) && [...open].some(entry => entry.point);
}, true);
addEventListener('keydown', () => { secondRightClick = false; }, true);
addEventListener('contextmenu', event => {
  if (!secondRightClick) return;
  secondRightClick = false;
  event.preventDefault();
  event.stopImmediatePropagation();
  closeAllPopovers();
}, true);

/** Where on a menu its opener is, in px: it grows out of exactly that spot, also after it was pushed in from an edge. */
export function anchorPoint(rect, side, left, top, width, height) {
  const within = (value, size) => Math.max(0, Math.min(size, value));
  const x = side === 'right' ? 0 : side === 'left' ? width : within((rect.left + rect.right) / 2 - left, width);
  const y = side === 'bottom' ? 0 : side === 'top' ? height : within((rect.top + rect.bottom) / 2 - top, height);
  return `${Math.round(x)}px ${Math.round(y)}px`;
}

/** Positions `pop` at `anchor` (an element or `{ x, y }`). placement: bottom | top | right | left; align: start | end | center. */
export function placePopover(pop, anchor, { placement = 'bottom', align = 'start', offset = 8, matchWidth = false } = {}) {
  const rect = anchor.getBoundingClientRect ? anchor.getBoundingClientRect() : { left: anchor.x, right: anchor.x, top: anchor.y, bottom: anchor.y, width: 0, height: 0 };
  // At least as wide as its trigger and as the app's menus, so a short list of short words is still comfortable to read.
  if (matchWidth && rect.width) pop.style.minWidth = `max(${rect.width}px, min(var(--menu-width), 100vw - 16px))`;
  const width = pop.offsetWidth, height = pop.offsetHeight, margin = 8;
  let side = placement;
  if (side === 'bottom' && rect.bottom + offset + height > innerHeight - margin && rect.top - offset - height >= margin) side = 'top';
  else if (side === 'top' && rect.top - offset - height < margin) side = 'bottom';
  else if (side === 'right' && rect.right + offset + width > innerWidth - margin) side = 'left';
  else if (side === 'left' && rect.left - offset - width < margin) side = 'right';
  let left, top;
  if (side === 'bottom' || side === 'top') {
    left = align === 'end' ? rect.right - width : align === 'center' ? rect.left + rect.width / 2 - width / 2 : rect.left;
    top = side === 'bottom' ? rect.bottom + offset : rect.top - offset - height;
  } else {
    left = side === 'right' ? rect.right + offset : rect.left - offset - width;
    top = align === 'end' ? rect.bottom - height : align === 'center' ? rect.top + rect.height / 2 - height / 2 : rect.top;
  }
  left = Math.max(margin, Math.min(innerWidth - width - margin, left));
  top = Math.max(margin, Math.min(innerHeight - height - margin, top));
  pop.style.left = `${left}px`;
  pop.style.top = `${top}px`;
  pop.dataset.placement = side;
  pop.style.setProperty('--trigger-anchor-point', anchorPoint(rect, side, left, top, width, height));
  return side;
}

/**
 * Opens a popover with `content` (element or HTML) next to `anchor`. Closes on outside press,
 * Escape and Tab; focus goes back to the trigger. Returns { el, close, update }.
 * Options: placement, align, offset, matchWidth, className, label (aria-label), role, onClose,
 * keepOthers (nested popovers keep their parent open), closeOnTab (default true).
 */
export function openPopover(content, anchor, options = {}) {
  const { className = '', label = '', role = 'dialog', onClose, keepOthers = false, closeOnTab = true } = options;
  if (!keepOthers) closeAllPopovers();
  const returnFocus = document.activeElement;
  const el = document.createElement('div');
  el.className = `popover ${className}`.trim();
  if (role) el.setAttribute('role', role);
  if (label) el.setAttribute('aria-label', label);
  if (typeof content === 'string') el.innerHTML = content; else if (content) el.append(content);
  const point = [anchor.x, anchor.y].every(Number.isFinite);
  const source = anchor instanceof Element ? anchor : point ? document.elementFromPoint(anchor.x, anchor.y) : document.activeElement;
  const scope = source?.closest('.chat-view[data-color], .chat-view[data-group], [data-orbi-overlay]');
  if (scope) {
    const colors = getComputedStyle(scope);
    el.dataset.orbiOverlay = '';
    for (const token of ['--accent', '--accent-foreground']) el.style.setProperty(token, colors.getPropertyValue(token));
  }
  document.body.append(el);
  if (anchor?.setAttribute) anchor.setAttribute('aria-expanded', 'true');
  placePopover(el, anchor, options);
  // The keyboard wants it now: the same animation, a millisecond long, so the clean-up at its end still runs.
  if (byKey) el.dataset.instant = '';
  if (!reduced()) {
    el.dataset.entering = 'true';
    el.addEventListener('animationend', function entered(event) { if (event.target !== el) return; delete el.dataset.entering; el.removeEventListener('animationend', entered); });
  }
  let closed = false;
  const onDown = event => { if (!el.contains(event.target) && !(anchor?.contains?.(event.target)) && ![...open].some(p => p.el !== entry.el && p.el.contains(event.target) && p.parent === entry)) close(); };
  const onKey = event => {
    if (event.key === 'Escape' && topmost() === entry) { event.preventDefault(); event.stopPropagation(); close(true); }
    else if (closeOnTab && event.key === 'Tab' && el.contains(document.activeElement)) {
      // Tab leaves the whole stack (a submenu too): focus goes back to the root's trigger before the browser's
      // own Tab step, so it continues from there instead of from a removed popover (focus would end on <body>).
      let root = entry;
      while (root.parent && open.has(root.parent)) root = root.parent;
      root.close(true);
    }
  };
  const onResize = () => close();
  function close(restoreFocus = true) {
    if (closed) return;
    closed = true;
    // Whether focus is in this popover or one nested in it, measured before the children close and take it with them.
    const inside = other => { for (let up = other.parent; up; up = up.parent) if (up === entry) return true; return false; };
    const held = el.contains(document.activeElement) || [...open].some(other => inside(other) && other.el.contains(document.activeElement));
    open.delete(entry);
    for (const child of [...open]) if (child.parent === entry) child.close(false);
    releaseFrames(entry);
    removeEventListener('pointerdown', onDown, true);
    removeEventListener('keydown', onKey, true);
    removeEventListener('resize', onResize);
    if (anchor?.setAttribute) anchor.setAttribute('aria-expanded', 'false');
    if (restoreFocus && anchor?.focus) anchor.focus({ preventScroll: true });
    // A popover at a point has no trigger to focus: give focus back to what had it, if it would be lost with the popover.
    else if (restoreFocus && held && returnFocus?.isConnected && !el.contains(returnFocus) && !returnFocus.closest('[data-exiting]')) returnFocus.focus?.({ preventScroll: true });
    onClose?.();
    if (reduced()) { el.remove(); return; }
    delete el.dataset.entering;
    el.toggleAttribute('data-instant', byKey);
    el.dataset.exiting = 'true';
    // What is fading is gone already: no screen reader and no key finds its rows any more.
    el.inert = true;
    el.setAttribute('aria-hidden', 'true');
    const done = () => el.remove();
    el.addEventListener('animationend', event => { if (event.target === el) done(); });
    setTimeout(done, exitLimit()); // only the safety net
  }
  const entry = { el, close, point: point && !(anchor instanceof Element), parent: keepOthers ? topmost() : null, update: () => { placePopover(el, anchor, options); hideFramesUnder(entry); } };
  open.add(entry);
  hideFramesUnder(entry);
  setTimeout(() => { if (closed) return; addEventListener('pointerdown', onDown, true); addEventListener('resize', onResize); });
  addEventListener('keydown', onKey, true);
  return entry;
}

/** The longest an exit may take before it is cleared away anyway; it follows the tempo (slow motion), so it cuts nothing off. */
const exitLimit = () => 100 * (parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--orbit-tempo')) || 1) + 100;

/**
 * Shows or hides a list that stands in the page itself (the composer's mention list) and folds it like a popover
 * (.popover-in-place, core/heroui.css). Called again for a list that is shown, it does nothing: a redraw restarts nothing.
 * While it fades it is not hidden yet but carries data-exiting: whoever asks whether it is open reads both.
 */
export function foldPanel(el, shown) {
  if (shown ? !el.hidden && !el.dataset.exiting : el.hidden || el.dataset.exiting) return;
  const move = shown ? 'entering' : 'exiting';
  delete el.dataset.entering;
  delete el.dataset.exiting;
  if (shown) el.hidden = false;
  const token = {};
  el._fold = token; // before the instant path too: an exit still on its way must not hide what was shown again
  if (byKey || reduced()) { el.hidden = !shown; return; }
  el.dataset[move] = 'true';
  const done = () => {
    if (el._fold !== token) return; // turned around meanwhile
    delete el.dataset[move];
    if (!shown) el.hidden = true;
  };
  el.addEventListener('animationend', function ended(event) { if (event.target !== el) return; el.removeEventListener('animationend', ended); done(); });
  setTimeout(done, shown ? 1000 : exitLimit());
}

const topmost = () => [...open].pop() || null;
export const closeAllPopovers = () => { for (const entry of [...open]) entry.close(false); };

/**
 * Keyboard navigation for a menu / list box: arrows, Home/End, type-ahead, Enter/Space.
 * Items are `itemSelector` matches that are not [data-disabled="true"] / :disabled.
 * The focused row gets real focus plus data-focused (and data-focus-visible from the keyboard).
 * onAction(item, event) runs on Enter, Space and click.
 */
export function listNavigation(container, { itemSelector = '.menu-item, .list-box-item', onAction, orientation = 'vertical', loop = true, typeahead = true, focusOnHover = true } = {}) {
  const items = () => [...container.querySelectorAll(itemSelector)].filter(item => item.dataset.disabled !== 'true' && !item.disabled && item.offsetParent !== null);
  let typed = '', typedAt = 0;
  const focus = (item, keyboard = false) => {
    if (!item) return;
    for (const other of container.querySelectorAll('[data-focused]')) if (other !== item) { other.removeAttribute('data-focused'); other.removeAttribute('data-focus-visible'); other.tabIndex = -1; }
    item.tabIndex = 0;
    item.dataset.focused = 'true';
    if (keyboard) item.dataset.focusVisible = 'true'; else item.removeAttribute('data-focus-visible');
    item.focus({ preventScroll: true });
    item.scrollIntoView?.({ block: 'nearest' });
  };
  const next = orientation === 'vertical' ? 'ArrowDown' : 'ArrowRight';
  const prev = orientation === 'vertical' ? 'ArrowUp' : 'ArrowLeft';
  const onKey = event => {
    const list = items();
    if (!list.length) return;
    const index = list.indexOf(document.activeElement.closest?.(itemSelector));
    let target = null;
    if (event.key === next) target = list[index < 0 ? 0 : loop ? (index + 1) % list.length : Math.min(list.length - 1, index + 1)];
    else if (event.key === prev) target = list[index < 0 ? list.length - 1 : loop ? (index - 1 + list.length) % list.length : Math.max(0, index - 1)];
    else if (event.key === 'Home') target = list[0];
    else if (event.key === 'End') target = list[list.length - 1];
    else if ((event.key === 'Enter' || event.key === ' ') && index >= 0 && !event.target.closest('input, textarea')) { event.preventDefault(); onAction?.(list[index], event); return; }
    else if (typeahead && event.key.length === 1 && !event.metaKey && !event.ctrlKey && !event.altKey && !event.target.closest('input, textarea')) {
      const now = Date.now();
      if (now - typedAt > 700) typed = '';
      typedAt = now; typed += event.key.toLocaleLowerCase();
      const start = Math.max(0, index) + (typed.length === 1 ? 1 : 0);
      target = [...list.slice(start), ...list.slice(0, start)].find(item => item.textContent.trim().toLocaleLowerCase().startsWith(typed));
    }
    if (target) { event.preventDefault(); focus(target, true); }
  };
  const onClick = event => { const item = event.target.closest(itemSelector); if (item && container.contains(item) && items().includes(item)) onAction?.(item, event); };
  const onMove = event => { if (!focusOnHover) return; const item = event.target.closest(itemSelector); if (item && items().includes(item) && item.dataset.focused !== 'true') focus(item); };
  container.addEventListener('keydown', onKey);
  container.addEventListener('click', onClick);
  container.addEventListener('pointermove', onMove);
  for (const item of container.querySelectorAll(itemSelector)) item.tabIndex = -1;
  return {
    focusFirst: (keyboard = true) => focus(items().find(item => item.dataset.selected === 'true' || item.getAttribute('aria-selected') === 'true') || items()[0], keyboard),
    focus,
    destroy: () => { container.removeEventListener('keydown', onKey); container.removeEventListener('click', onClick); container.removeEventListener('pointermove', onMove); },
  };
}
