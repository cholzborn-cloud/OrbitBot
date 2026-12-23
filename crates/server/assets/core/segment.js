// Segment (HeroUI Pro, ADR 19): a segmented control for a small set of mutually exclusive options.
// Plain rebuild of <Segment> / <Segment.Item> / <Segment.Separator>: a radiogroup of toggle buttons
// with ONE selection indicator that glides (translate, width, height) to the chosen item.
// Keyboard (WAI-ARIA APG radio group): arrows and Home / End move AND select, the chosen item is the
// only Tab stop. React Aria parity: items carry data-selected, data-disabled, data-hovered,
// data-pressed and data-focus-visible, so the gallery can force every state.
//
//   const seg = createSegment({ items: [{ id: 'day', label: 'Day' }, { id: 'week', label: 'Week' }],
//                               defaultSelectedKey: 'day', size: 'sm', onSelectionChange: id => … });
//   host.append(seg.el);
//
// Template strings: segmentHtml(options) gives the same markup; hydrateSegment(root, options) wires it.
import { esc, reducedMotion } from './ui.js';
import { pressStates } from './popover.js';

const SIZES = ['sm', 'md', 'lg'];
const KEYS = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 };
const attrs = (object = {}) => Object.entries(object).filter(([, v]) => v !== false && v != null).map(([k, v]) => (v === true ? ` ${esc(k)}` : ` ${esc(k)}="${esc(v)}"`)).join('');
const itemData = item => (typeof item === 'string' ? { id: item, label: item } : item);
const INDICATOR = variant => `<span class="segment__indicator${variant === 'ghost' ? ' segment__indicator--ghost' : ''}" data-slot="segment-indicator" aria-hidden="true"></span>`;

/** The separator of one item: its own `separator` (true or a span attribute object) wins over the group's `separators`. */
const separatorOf = (item, separators) => (item.separator != null ? item.separator : separators);
const SEPARATOR = extra => `<span class="segment__separator" data-slot="segment-separator" aria-hidden="true"${typeof extra === 'object' ? attrs(extra) : ''}></span>`;

/** Inner HTML of one item: separator, then the render function's markup, or icon + escaped label. */
function itemContent(item, state, separators) {
  const body = item.render ? item.render(state) : `${item.icon || ''}${item.label != null && item.label !== '' ? `<span>${esc(item.label)}</span>` : ''}`;
  const separator = separatorOf(item, separators);
  return `${separator ? SEPARATOR(separator) : ''}${body}`;
}

/**
 * The segment as an HTML string. Options:
 *   items: [{ id, label, icon (svg markup), ariaLabel, disabled, attrs, separator (true, or attributes for the
 *   <Segment.Separator> span; place it per item like the docs), render({ isSelected, isDisabled }) → html }]
 *   selectedKey | defaultSelectedKey (selectedKey: null shows no selection), size 'sm'|'md'|'lg', variant 'default'|'ghost',
 *   disabled, separators (shorthand: a separator in every item),
 *   label (aria-label of the group), id, className, attrs (extra attributes on the root),
 *   role 'radiogroup' (default, React Aria's ToggleButtonGroup) | 'tablist' (tabs with aria-selected; pass
 *   aria-controls per item in attrs). Never add the legacy .tabs / .filter / .oo-tab classes: core/slider.js would add a second indicator.
 */
export function segmentHtml({ items = [], selectedKey, defaultSelectedKey, size = 'md', variant = 'default', disabled = false, separators = false, label = '', id = '', className = '', attrs: rootAttrs = {}, role = 'radiogroup' } = {}) {
  const tabs = role === 'tablist';
  const list = items.map(itemData);
  const sz = SIZES.includes(size) ? size : 'md';
  const ghost = variant === 'ghost';
  // An explicit selectedKey (also null: nothing chosen) wins over defaultSelectedKey, like React Aria.
  const key = selectedKey !== undefined ? selectedKey : defaultSelectedKey;
  const chosen = key == null ? null : String(key);
  const stop = list.find(item => String(item.id) === chosen && !item.disabled && !disabled) || list.find(item => !item.disabled && !disabled);
  const buttons = list.map(item => {
    const isSelected = chosen != null && String(item.id) === chosen;
    const isDisabled = !!(disabled || item.disabled);
    const cls = `segment__item segment__item--${sz}${ghost ? ' segment__item--ghost' : ''}`;
    return `<button type="button" class="${cls}" data-slot="segment-item" role="${tabs ? 'tab' : 'radio'}" data-key="${esc(item.id)}" ${tabs ? 'aria-selected' : 'aria-checked'}="${isSelected}"${isSelected ? ' data-selected="true"' : ''}${isDisabled ? ' disabled data-disabled="true"' : ''} tabindex="${item === stop ? 0 : -1}"${item.ariaLabel ? ` aria-label="${esc(item.ariaLabel)}"` : ''}${attrs(item.attrs)}>${itemContent(item, { isSelected, isDisabled }, separators)}${isSelected ? INDICATOR(variant) : ''}</button>`;
  }).join('');
  const rootCls = `segment segment--${sz}${ghost ? ' segment--ghost' : ''}${className ? ` ${className}` : ''}`;
  return `<div class="${esc(rootCls)}" data-slot="segment" role="${tabs ? 'tablist' : 'radiogroup'}" aria-orientation="horizontal" data-orientation="horizontal"${id ? ` id="${esc(id)}"` : ''}${label ? ` aria-label="${esc(label)}"` : ''}${disabled ? ' aria-disabled="true" data-disabled="true"' : ''}${attrs(rootAttrs)}>${buttons}</div>`;
}

/**
 * Wires a segment root (from segmentHtml or the server's markup). Options: onSelectionChange(id, event),
 * controlled (true: a click only reports, the owner calls setSelectedKey), items (for render functions),
 * activation 'automatic' (arrows select, APG default) | 'manual' (arrows only move focus).
 * Returns { el, get selectedKey, setSelectedKey(id | null: clears), setDisabled(bool), destroy() }.
 */
export function hydrateSegment(el, { onSelectionChange, controlled = false, items = null, activation = 'automatic' } = {}) {
  const buttons = () => [...el.querySelectorAll(':scope > .segment__item')];
  const enabled = () => buttons().filter(button => !button.disabled && button.dataset.disabled !== 'true');
  const byKey = key => buttons().find(button => button.dataset.key === String(key));
  const ghost = el.classList.contains('segment--ghost');
  const checked = el.getAttribute('role') === 'tablist' ? 'aria-selected' : 'aria-checked';
  const dataFor = key => items?.map(itemData).find(item => String(item.id) === String(key));
  let indicator = el.querySelector('.segment__indicator');
  const cleanups = buttons().map(pressStates);
  // Items that are disabled on their own (not through the whole group), so setDisabled(false) keeps them off.
  const ownDisabled = new Set(items ? items.map(itemData).filter(item => item.disabled).map(item => String(item.id))
    : el.dataset.disabled === 'true' ? [] : buttons().filter(button => button.disabled).map(button => button.dataset.key));

  function rerenderItem(button) {
    const item = dataFor(button.dataset.key);
    if (!item?.render) return;
    const state = { isSelected: button.dataset.selected === 'true', isDisabled: button.dataset.disabled === 'true' };
    const keep = button.querySelector('.segment__indicator');
    // The item keeps the separator it was built with (per item, or the group's shorthand).
    const separator = button.querySelector(':scope > .segment__separator');
    button.innerHTML = itemContent({ ...item, separator: false }, state, false);
    if (separator) button.prepend(separator);
    if (keep) button.append(keep);
  }

  /** No item chosen (selectedKey null): every item unchecked, the indicator gone, the first enabled item is the Tab stop. */
  function clear() {
    const previous = el.querySelector(':scope > .segment__item[data-selected="true"]');
    for (const button of buttons()) { button.setAttribute(checked, 'false'); button.removeAttribute('data-selected'); }
    indicator?.remove();
    if (previous) rerenderItem(previous);
    rove();
  }

  function select(key, { focus = false } = {}) {
    if (key == null) { clear(); return; }
    const target = byKey(key);
    const previous = el.querySelector(':scope > .segment__item[data-selected="true"]');
    if (!target || target === previous) { if (focus) target?.focus(); return; }
    const from = indicator?.isConnected ? indicator.getBoundingClientRect() : null;
    for (const button of buttons()) {
      const on = button === target;
      button.setAttribute(checked, String(on));
      if (on) button.dataset.selected = 'true'; else button.removeAttribute('data-selected');
    }
    if (previous) rerenderItem(previous);
    rerenderItem(target);
    if (!indicator) { const t = document.createElement('template'); t.innerHTML = INDICATOR(ghost ? 'ghost' : 'default'); indicator = t.content.firstElementChild; }
    target.append(indicator);
    rove();
    if (focus) target.focus();
    if (!from || reducedMotion() || el.closest('[data-reduce-motion="true"]')) return;
    // FLIP: start where the indicator was, then let the CSS transition (translate, width, height) glide it home.
    const to = target.getBoundingClientRect();
    indicator.style.transition = 'none';
    indicator.style.translate = `${from.left - to.left}px ${from.top - to.top}px`;
    indicator.style.width = `${from.width}px`;
    indicator.style.height = `${from.height}px`;
    indicator.getBoundingClientRect();
    indicator.style.transition = '';
    indicator.style.translate = '';
    indicator.style.width = '';
    indicator.style.height = '';
  }

  /** Roving tabindex: the chosen enabled item (else the first enabled one) is the single Tab stop. */
  function rove() {
    const list = enabled();
    const stop = list.find(button => button.dataset.selected === 'true') || list[0];
    for (const button of buttons()) button.tabIndex = button === stop ? 0 : -1;
  }

  function choose(button, event) {
    if (!button || button.disabled || button.dataset.disabled === 'true') return;
    const key = button.dataset.key;
    if (button.dataset.selected === 'true') return;
    if (!controlled) select(key);
    onSelectionChange?.(key, event);
  }

  const onClick = event => choose(event.target.closest('.segment__item'), event);
  const onKey = event => {
    const current = event.target.closest?.('.segment__item');
    if (!current || event.altKey || event.ctrlKey || event.metaKey) return;
    const list = enabled();
    const index = list.indexOf(current);
    let next = null;
    if (event.key in KEYS) {
      const rtl = getComputedStyle(el).direction === 'rtl' && (event.key === 'ArrowLeft' || event.key === 'ArrowRight');
      const step = KEYS[event.key] * (rtl ? -1 : 1);
      next = list[(index + step + list.length) % list.length];
    } else if (event.key === 'Home') next = list[0];
    else if (event.key === 'End') next = list[list.length - 1];
    if (!next) return;
    event.preventDefault();
    event.stopPropagation(); // the app-wide choice-row handler in core/ui.js must not move a second time
    next.focus();
    if (activation === 'automatic') choose(next, event);
  };
  el.addEventListener('click', onClick);
  el.addEventListener('keydown', onKey);
  el._hydrated = true; // core/slider.js leaves the click of a hydrated segment to it (a property: data attributes are part of its key)
  rove();

  return {
    el,
    get selectedKey() { return el.querySelector(':scope > .segment__item[data-selected="true"]')?.dataset.key ?? null; },
    setSelectedKey: key => select(key),
    setDisabled(on) {
      if (on) { el.dataset.disabled = 'true'; el.setAttribute('aria-disabled', 'true'); } else { el.removeAttribute('data-disabled'); el.removeAttribute('aria-disabled'); }
      for (const button of buttons()) {
        const off = on || ownDisabled.has(button.dataset.key);
        button.disabled = off;
        if (off) button.dataset.disabled = 'true'; else button.removeAttribute('data-disabled');
      }
      rove();
    },
    destroy() { el.removeEventListener('click', onClick); el.removeEventListener('keydown', onKey); cleanups.forEach(fn => fn()); delete el._hydrated; },
  };
}

/** Builds and wires a segment. Same options as segmentHtml plus those of hydrateSegment. */
export function createSegment(options = {}) {
  const t = document.createElement('template');
  t.innerHTML = segmentHtml(options);
  return hydrateSegment(t.content.firstElementChild, options);
}
