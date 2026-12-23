// HeroUI Pro Checkbox Button Group (ADR 19): card-style multi choice. Also the engine of
// core/radio-button-group.js (same anatomy, single choice), so both behave the same.
// Markup follows HeroUI (BEM classes, data-slot, React Aria data attributes) so the gallery can
// force every state; the cards are native <button role="checkbox|radio"> so delegated click
// handlers and [aria-checked] selectors in the app keep working. Styles: core/<name>.css.
// options.ripple puts HeroUI's Pressable Feedback ripple in every card (needs core/pressable-feedback.css).
import { esc } from './ui.js';
import { svg } from './icons.js';
import { pressStates } from './popover.js';
import { bindPressableFeedback, rippleHtml } from './pressable-feedback.js';

const KINDS = {
  checkbox: { block: 'checkbox-button-group', group: 'checkbox-group', role: 'group', itemRole: 'checkbox', multiple: true },
  radio: { block: 'radio-button-group', group: 'radio-group', role: 'radiogroup', itemRole: 'radio', multiple: false },
};
let uid = 0;

const CHECKMARK = svg('check', 12).replace('<svg ', '<svg data-slot="checkbox-default-indicator--checkmark" ');
/** Filled circle with the check cut out (Gravity UI circle-check-fill): the custom indicator of the HeroUI demos. */
export const circleCheck = () => svg('circleCheckFill', 24);

const ROOT_OWN = new Set(['id', 'class', 'role', 'data-slot']);
const strings = value => (value == null ? [] : (Array.isArray(value) ? value : [value])).map(String);
const iconHtml = icon => !icon ? '' : String(icon).trimStart().startsWith('<') ? icon : svg(icon, 24);
const attrsHtml = attrs => Object.entries(attrs || {}).filter(([, value]) => value != null && value !== false)
  .map(([name, value]) => /^[a-z][a-z0-9-]*$/i.test(name) ? ` ${name}="${esc(value === true ? '' : value)}"` : '').join('');

function indicatorHtml(kind, indicator) {
  const { block } = KINDS[kind];
  if (indicator === false || indicator === 'none') return '';
  if (typeof indicator === 'string' && indicator !== 'default') return `<span class="${block}__indicator" data-slot="${block}-indicator" data-custom="true" aria-hidden="true">${indicator}</span>`;
  return kind === 'checkbox'
    ? `<span class="checkbox__control ${block}__indicator" data-slot="${block}-indicator" aria-hidden="true"><span class="checkbox__indicator" data-slot="checkbox-indicator">${CHECKMARK}</span></span>`
    : `<span class="radio__control ${block}__indicator" data-slot="${block}-indicator" aria-hidden="true"><span class="radio__indicator" data-slot="radio-indicator"></span></span>`;
}

/** The inside of one card: indicator, icon, then the content (label, description, extra content), or render(selected). */
function itemInner(kind, item, selected, indicator) {
  const { block } = KINDS[kind];
  const own = item.render ? item.render(selected) : null;
  const body = own != null
    ? (typeof own === 'string' ? own : `<span data-${block}-render></span>`)
    : `<span class="${block}__item-content" data-slot="${block}-item-content">${item.label != null ? `<span class="label" data-slot="label">${esc(item.label)}</span>` : ''}${item.description != null ? `<span class="description" data-slot="description">${esc(item.description)}</span>` : ''}${typeof item.content === 'string' ? item.content : ''}</span>`;
  const icon = item.icon ? `<span class="${block}__item-icon" data-slot="${block}-item-icon" aria-hidden="true">${iconHtml(item.icon)}</span>` : '';
  return `${indicatorHtml(kind, item.indicator ?? indicator)}${icon}${body}`;
}

/** Hidden form fields for options.name: one per chosen value, so a surrounding <form> submits them (FormData.getAll(name)). */
const hiddenInputs = (name, values) => values.map(value => `<input type="hidden" name="${esc(name)}" value="${esc(value)}" data-button-group-input>`).join('');

/** HTML string of a whole group (see createCheckboxButtonGroup for the options). Text is escaped; icon, content and indicator are trusted markup. */
export function buttonGroupHtml(kind, options = {}) {
  const { block, group, role, itemRole, multiple } = KINDS[kind];
  const { items = [], label = '', description = '', ariaLabel = '', layout = 'flex', columns, variant = 'secondary', indicator = 'default', disabled = false, invalid = false, errorMessage = '', ripple = false, className = '', id = '', name = '', required = false, readOnly = false, orientation = 'vertical' } = options;
  const chosen = strings(options.value ?? options.defaultValue);
  const base = id || `${block}-${++uid}`;
  const values = items.map((item, index) => String(item.value ?? index));
  const firstEnabled = values.find((_value, index) => !disabled && !items[index].disabled);
  const tabStop = multiple ? null : (values.find((value, index) => chosen.includes(value) && !disabled && !items[index].disabled) ?? firstEnabled);
  const classes = [group, `${group}--${variant}`, block, layout === 'grid' ? `${block}--grid` : '', className].filter(Boolean).join(' ');
  const rootAttrs = [
    id ? ` id="${esc(id)}"` : '', ` data-slot="${block}"`, ` role="${role}"`,
    label ? ` aria-labelledby="${base}-label"` : ariaLabel ? ` aria-label="${esc(ariaLabel)}"` : '',
    description ? ` aria-describedby="${base}-description"` : '',
    multiple ? '' : ` aria-orientation="${orientation === 'horizontal' ? 'horizontal' : 'vertical'}" data-orientation="${orientation === 'horizontal' ? 'horizontal' : 'vertical'}"`,
    columns ? ` data-columns="${esc(columns)}"` : '',
    disabled ? ' aria-disabled="true" data-disabled="true"' : '',
    invalid ? ' aria-invalid="true" data-invalid="true"' : '',
    ripple ? ' data-ripple="true"' : '',
    required ? ' aria-required="true" data-required="true"' : '', readOnly ? ' aria-readonly="true" data-readonly="true"' : '',
    name ? ` data-name="${esc(name)}"` : '',
    // options.attrs: extra attributes on the root (data-part, hidden ...); the group's own id, class and role stay.
    attrsHtml(Object.fromEntries(Object.entries(options.attrs || {}).filter(([key]) => !ROOT_OWN.has(key.toLowerCase())))),
  ].join('');
  const rippleLayer = ripple ? rippleHtml(ripple === true ? {} : ripple) : '';
  const cards = items.map((item, index) => {
    const value = values[index], selected = chosen.includes(value), off = disabled || !!item.disabled;
    const attrs = [
      ` data-value="${esc(value)}"`, ` role="${itemRole}"`, ` aria-checked="${selected}"`,
      selected ? ' data-selected="true"' : '', off ? ' disabled data-disabled="true"' : '', item.disabled ? ' data-own-disabled="true"' : '',
      invalid ? ' data-invalid="true"' : '', readOnly ? ' data-readonly="true"' : '',
      multiple ? '' : ` tabindex="${value === tabStop ? 0 : -1}"`,
      item.ariaLabel ? ` aria-label="${esc(item.ariaLabel)}"` : '', item.title ? ` title="${esc(item.title)}"` : '',
      attrsHtml(item.attrs),
    ].join('');
    return `<button type="button" class="${block}__item${item.className ? ` ${esc(item.className)}` : ''}" data-slot="${block}-item"${attrs}>${rippleLayer}${itemInner(kind, item, selected, indicator)}</button>`;
  }).join('');
  const inputs = name ? hiddenInputs(name, values.filter(value => chosen.includes(value))) : '';
  return `<div class="${esc(classes)}"${rootAttrs}>${label ? `<span class="label" data-slot="label" id="${base}-label">${esc(label)}</span>` : ''}${description ? `<span class="description" data-slot="description" id="${base}-description">${esc(description)}</span>` : ''}${cards}${inputs}${invalid && errorMessage ? `<span class="field-error" data-slot="field-error" data-visible="true" role="alert">${esc(errorMessage)}</span>` : ''}</div>`;
}

/**
 * Adds the behaviour to a group rendered by buttonGroupHtml (or by the create functions): toggling,
 * radio arrow keys with a roving tab stop, React Aria state attributes, optional ripple.
 * Returns { el, getValue, setValue, setItems, setDisabled, destroy }.
 */
export function mountButtonGroup(kind, el, options = {}) {
  const { block, multiple } = KINDS[kind];
  let opts = options;
  let cleanups = [];
  const cards = () => [...el.querySelectorAll(`:scope > .${block}__item`)];
  const enabled = () => cards().filter(card => !card.disabled);
  const getValue = () => { const list = cards().filter(card => card.dataset.selected === 'true').map(card => card.dataset.value); return multiple ? list : (list[0] ?? null); };
  const fill = (card, item) => { // element / render-prop content that cannot travel in an HTML string
    if (!card || !item) return;
    const holder = card.querySelector(`[data-${block}-render]`);
    const own = holder && item.render?.(card.dataset.selected === 'true');
    if (holder && own instanceof Node) holder.replaceWith(own);
    if (!item.render && item.content instanceof Node) card.querySelector(`.${block}__item-content`)?.append(item.content);
  };
  const syncInputs = () => { // options.name: the hidden form fields follow the selection
    if (!el.dataset.name) return;
    for (const input of el.querySelectorAll(':scope > input[data-button-group-input]')) input.remove();
    const holder = document.createElement('template');
    holder.innerHTML = hiddenInputs(el.dataset.name, strings(getValue()));
    el.insertBefore(holder.content, el.querySelector(':scope > .field-error'));
  };
  const bind = () => {
    for (const stop of cleanups) stop();
    cleanups = cards().map(card => pressStates(card));
    cards().forEach((card, index) => fill(card, (opts.items || [])[index]));
  };
  const paint = (card, on) => {
    card.setAttribute('aria-checked', String(on));
    if (on) card.dataset.selected = 'true'; else card.removeAttribute('data-selected');
    const item = (opts.items || [])[cards().indexOf(card)];
    if (item?.render) { // render prop: draw the card again with its new state (the running ripple stays)
      const focused = document.activeElement === card;
      const ripple = card.querySelector(':scope > .pressable-feedback__ripple');
      card.innerHTML = itemInner(kind, item, on, opts.indicator ?? 'default');
      if (ripple) card.prepend(ripple);
      fill(card, item);
      if (focused) card.focus({ preventScroll: true });
    }
  };
  const roving = () => {
    if (multiple) return;
    const list = enabled(), stop = list.find(card => card.dataset.selected === 'true') || list[0];
    for (const card of cards()) card.tabIndex = card === stop ? 0 : -1;
  };
  const setValue = value => {
    const chosen = strings(value);
    for (const card of cards()) { const on = chosen.includes(card.dataset.value); if ((card.dataset.selected === 'true') !== on) paint(card, on); }
    roving();
    syncInputs();
  };
  const choose = (card, event) => {
    if (!card || card.disabled || el.dataset.disabled === 'true' || el.dataset.readonly === 'true') return;
    if (opts.controlled) { // React's controlled mode: only report the next value; the owner calls setValue()
      const value = card.dataset.value, now = strings(getValue());
      if (!multiple && now.includes(value)) return;
      const next = multiple ? (now.includes(value) ? now.filter(v => v !== value) : [...now, value]) : value;
      opts.onChange?.(next, { item: card, value, event });
      return;
    }
    if (multiple) paint(card, card.dataset.selected !== 'true');
    else {
      if (card.dataset.selected === 'true') return;
      for (const other of cards()) if (other !== card && other.dataset.selected === 'true') paint(other, false);
      paint(card, true);
      roving();
    }
    syncInputs();
    opts.onChange?.(getValue(), { item: card, value: card.dataset.value, event });
  };
  const onClick = event => {
    const card = event.target.closest(`.${block}__item`);
    if (card && card.parentElement === el) choose(card, event);
  };
  const onKey = event => { // APG radio group: arrows move and choose (wrapping, disabled skipped), Home / End jump
    if (multiple) return;
    const keys = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1, Home: 0, End: 0 };
    const card = event.target.closest(`.${block}__item`);
    if (!card || !(event.key in keys) || event.altKey || event.metaKey || event.ctrlKey) return;
    const list = enabled(), index = list.indexOf(card);
    if (!list.length || index < 0) return;
    event.preventDefault();
    event.stopPropagation(); // core/ui.js moves every [role=radio] row from the document; this group moves itself
    const step = keys[event.key] * (getComputedStyle(el).direction === 'rtl' && /Left|Right/.test(event.key) ? -1 : 1);
    const next = event.key === 'Home' ? list[0] : event.key === 'End' ? list[list.length - 1] : list[(index + step + list.length) % list.length];
    next.focus();
    if (el.dataset.readonly !== 'true') choose(next, event);
  };
  el.addEventListener('click', onClick);
  el.addEventListener('keydown', onKey);
  const unbindRipple = bindPressableFeedback(el); // hover, press and keyboard ripple of options.ripple (no-op without layers)
  bind();
  roving();
  return {
    el,
    getValue,
    setValue,
    /** Replaces the cards (and keeps or sets the value). */
    setItems(items, value = getValue()) {
      opts = { ...opts, items, value };
      const fresh = document.createElement('template');
      fresh.innerHTML = buttonGroupHtml(kind, { ...opts, label: '', description: '', errorMessage: '', disabled: el.dataset.disabled === 'true' });
      for (const card of cards()) card.remove();
      const after = el.querySelector(':scope > .field-error');
      for (const card of fresh.content.firstElementChild.querySelectorAll(`:scope > .${block}__item`)) el.insertBefore(card, after);
      bind();
      roving();
      syncInputs();
    },
    setDisabled(off) {
      if (off) { el.dataset.disabled = 'true'; el.setAttribute('aria-disabled', 'true'); } else { el.removeAttribute('data-disabled'); el.removeAttribute('aria-disabled'); }
      cards().forEach(card => {
        const own = card.dataset.ownDisabled === 'true';
        card.disabled = off || own;
        if (off || own) card.dataset.disabled = 'true'; else card.removeAttribute('data-disabled');
      });
      roving();
    },
    destroy() {
      for (const stop of cleanups) stop();
      cleanups = [];
      el.removeEventListener('click', onClick);
      el.removeEventListener('keydown', onKey);
      unbindRipple();
    },
  };
}

const build = (kind, options) => {
  const template = document.createElement('template');
  template.innerHTML = buttonGroupHtml(kind, options);
  return mountButtonGroup(kind, template.content.firstElementChild, options);
};

/**
 * Checkbox Button Group. options:
 *   items: [{ value, label, description, icon (icon name or svg markup), content (markup or Node, below the description),
 *             render(selected) → markup | Node (replaces the card content), indicator, disabled, ariaLabel, title, className, attrs: { 'data-x': … } }]
 *   value / defaultValue: array of values · label, description, ariaLabel · layout: 'flex' | 'grid', columns (grid)
 *   variant: 'secondary' (default) | 'primary' · indicator: 'default' | false | custom svg markup (shown when selected)
 *   attrs: { 'data-x': … } on the root (not id, class, role) · disabled, invalid, errorMessage, className, id · onChange(values, { item, value, event })
 *   ripple: true | rippleHtml options of core/pressable-feedback.js (HeroUI's PressableFeedback.Ripple in each card)
 *   controlled: true → a press only calls onChange(next value); the selection changes when you call setValue (HeroUI `value`)
 *   name (hidden form fields per chosen value), required (aria-required), readOnly (focusable, not changeable)
 *   orientation: 'vertical' (default) | 'horizontal' (radio groups: aria-orientation, as React Aria)
 * Returns { el, getValue, setValue, setItems, setDisabled, destroy }. Values are strings.
 */
export const createCheckboxButtonGroup = (options = {}) => build('checkbox', options);
/** The same group as an HTML string (template-string call sites); add the behaviour with mountCheckboxButtonGroup. */
export const checkboxButtonGroupHtml = (options = {}) => buttonGroupHtml('checkbox', options);
/** Adds the behaviour to markup from checkboxButtonGroupHtml. options: { onChange, items (only for render / Node content) }. */
export const mountCheckboxButtonGroup = (el, options = {}) => mountButtonGroup('checkbox', el, options);
