// Cell Switch (HeroUI Pro, ADR 19): a switch styled as a settings cell; a click anywhere in the row
// toggles it. Plain rebuild of <CellSwitch> / .Trigger / .Label / .Control on HeroUI's Switch: the
// row is a <label> around a visually hidden native <input type="checkbox" role="switch">, so Space,
// screen readers and forms work without script. React Aria parity: root and trigger carry
// data-selected and data-disabled, the trigger data-hovered, data-pressed and data-focus-visible.
//
//   const cell = createCellSwitch({ label: 'Sound', selected: true, onChange: on => save(on) });
//   host.append(cell.el);
//
// Template strings: cellSwitchHtml(options) gives the same markup (it looks right from CSS alone);
// hydrateCellSwitch(root, options) wires it. switchHtml / createSwitch give the bare HeroUI switch.
import { esc } from './ui.js';
import { isKeyboardModality, pressStates } from './popover.js';

let uid = 0;
const attrs = (object = {}) => Object.entries(object).filter(([, v]) => v !== false && v != null).map(([k, v]) => (v === true ? ` ${esc(k)}` : ` ${esc(k)}="${esc(v)}"`)).join('');
const THUMB = '<span class="switch__thumb" data-slot="switch-thumb"></span>';
/** The switch control; `inner` replaces the default thumb (CellSwitch.Control children), `extraAttrs` land on the span. */
const CONTROL = (extra = '', inner = '', extraAttrs = {}) => `<span class="switch__control${extra}" data-slot="${extra ? 'cell-switch-control' : 'switch-control'}" aria-hidden="true"${attrs(extraAttrs)}>${inner || THUMB}</span>`;
const input = ({ selected, disabled, ariaLabel, name, value, inputAttrs, id }) =>
  `<input type="checkbox" role="switch"${id ? ` id="${esc(id)}"` : ''}${selected ? ' checked' : ''}${disabled ? ' disabled' : ''}${ariaLabel ? ` aria-label="${esc(ariaLabel)}"` : ''}${name ? ` name="${esc(name)}"` : ''}${value != null ? ` value="${esc(value)}"` : ''}${attrs(inputAttrs)}>`;
const state = (selected, disabled) => `${selected ? ' data-selected="true"' : ''}${disabled ? ' data-disabled="true"' : ''}`;

/**
 * The cell switch as an HTML string. Options:
 *   label (text), description (text, wraps under the label), content (raw HTML instead of label/description; mark its
 *   title data-slot="label" and its helper text data-slot="description": hydrate names and describes the switch with them),
 *   control (raw HTML instead of the default thumb, CellSwitch.Control children), selected | defaultSelected, disabled,
 *   variant 'default'|'secondary', ariaLabel, name, value, id (of the input), inputAttrs (extra attributes on the input,
 *   e.g. { 'data-toggle': 'sound' }), triggerAttrs, labelAttrs, controlAttrs (extra attributes on those parts),
 *   className, attrs (on the root).
 */
export function cellSwitchHtml({ label = '', description = '', content = '', control = '', selected, defaultSelected, disabled = false, variant = 'default', ariaLabel = '', name = '', value, id = '', inputAttrs = {}, triggerAttrs = {}, labelAttrs = {}, controlAttrs = {}, className = '', attrs: rootAttrs = {} } = {}) {
  const on = !!(selected ?? defaultSelected);
  const secondary = variant === 'secondary';
  // The label names the switch and the description describes it (not both in the name, as a bare <label> would).
  const key = ++uid;
  const named = !content && !ariaLabel;
  const body = content || `<span class="cell-switch__label" data-slot="cell-switch-label"${description ? '' : ` id="cell-switch-label-${key}"`}${attrs(labelAttrs)}>${description ? `<span class="label" data-slot="label" id="cell-switch-label-${key}">${esc(label)}</span><span class="description" data-slot="description" id="cell-switch-description-${key}">${esc(description)}</span>` : esc(label)}</span>`;
  const aria = { ...(named ? { 'aria-labelledby': `cell-switch-label-${key}` } : {}), ...(description && !content ? { 'aria-describedby': `cell-switch-description-${key}` } : {}), ...inputAttrs };
  return `<div class="switch switch--md cell-switch${secondary ? ' cell-switch--secondary' : ''}${className ? ` ${esc(className)}` : ''}" data-slot="cell-switch"${state(on, disabled)}${attrs(rootAttrs)}>`
    + `<label class="switch__content cell-switch__trigger cell-switch__trigger--${secondary ? 'secondary' : 'default'}" data-slot="cell-switch-trigger"${state(on, disabled)}${attrs(triggerAttrs)}>`
    + `${input({ selected: on, disabled, ariaLabel, name, value, inputAttrs: aria, id })}${body}`
    + `${CONTROL(` cell-switch__control${secondary ? ' cell-switch__control--secondary' : ''}`, control, controlAttrs)}</label></div>`;
}

/** The bare HeroUI switch (no cell): control plus an optional visible label. size 'sm'|'md'|'lg'. */
export function switchHtml({ label = '', selected, defaultSelected, disabled = false, size = 'md', ariaLabel = '', name = '', value, id = '', inputAttrs = {}, className = '', attrs: rootAttrs = {} } = {}) {
  const on = !!(selected ?? defaultSelected);
  return `<div class="switch switch--${['sm', 'lg'].includes(size) ? size : 'md'}${className ? ` ${esc(className)}` : ''}" data-slot="switch"${state(on, disabled)}${attrs(rootAttrs)}>`
    + `<label class="switch__content" data-slot="switch-content"${state(on, disabled)}>${input({ selected: on, disabled, ariaLabel, name, value, inputAttrs, id })}${CONTROL()}${label ? `<span class="label" data-slot="label">${esc(label)}</span>` : ''}</label></div>`;
}

/**
 * Wires a cell switch or bare switch root. Options: onChange(selected, event), controlled (true: a toggle
 * only reports, the owner calls setSelected). Returns { el, input, get selected, setSelected(bool), setDisabled(bool), destroy() }.
 */
export function hydrateCellSwitch(el, { onChange, controlled = false } = {}) {
  const box = el.querySelector('input[role="switch"]');
  const trigger = el.querySelector('.switch__content');
  // Custom content: name and describe the switch by the parts it marks (the regular label / description path does this in the markup).
  const link = (attr, selector, prefix) => {
    if (box.hasAttribute(attr) || (attr === 'aria-labelledby' && box.hasAttribute('aria-label'))) return;
    const part = trigger.querySelector(selector);
    if (!part) return;
    if (!part.id) part.id = `${prefix}-${++uid}`;
    box.setAttribute(attr, part.id);
  };
  link('aria-labelledby', '[data-slot="label"]', 'cell-switch-label');
  link('aria-describedby', '[data-slot="description"]', 'cell-switch-description');
  const sync = () => {
    for (const node of [el, trigger]) {
      if (box.checked) node.dataset.selected = 'true'; else node.removeAttribute('data-selected');
      if (box.disabled) node.dataset.disabled = 'true'; else node.removeAttribute('data-disabled');
    }
  };
  const onInput = event => {
    if (controlled) { box.checked = !box.checked; onChange?.(!box.checked, event); return; }
    sync();
    onChange?.(box.checked, event);
  };
  // Hover and press are mirrored on the trigger (key events bubble up from the input); focus lives on the hidden input.
  const cleanup = pressStates(trigger);
  const onFocus = () => { if (isKeyboardModality()) trigger.dataset.focusVisible = 'true'; };
  const onBlur = () => { trigger.removeAttribute('data-focus-visible'); trigger.removeAttribute('data-pressed'); };
  box.addEventListener('change', onInput);
  box.addEventListener('focus', onFocus);
  box.addEventListener('blur', onBlur);
  sync();
  return {
    el,
    input: box,
    get selected() { return box.checked; },
    setSelected(on) { box.checked = !!on; sync(); },
    setDisabled(on) { box.disabled = !!on; sync(); },
    destroy() {
      cleanup();
      box.removeEventListener('change', onInput);
      box.removeEventListener('focus', onFocus);
      box.removeEventListener('blur', onBlur);
    },
  };
}

// A switch from switchHtml() that nobody hydrated still moves with its checkbox: its data-selected would else keep the look
// it was drawn with until the next redraw. After the element's own listeners, so a controlled one is already put back.
document.addEventListener('change', event => {
  const box = event.target;
  if (!box.matches?.('.switch input[role="switch"]')) return;
  for (const node of [box.closest('.switch'), box.closest('.switch__content')]) {
    if (box.checked) node?.setAttribute('data-selected', 'true'); else node?.removeAttribute('data-selected');
  }
});

const build = html => { const t = document.createElement('template'); t.innerHTML = html; return t.content.firstElementChild; };
/** Builds and wires a cell switch. Same options as cellSwitchHtml plus those of hydrateCellSwitch. */
export const createCellSwitch = (options = {}) => hydrateCellSwitch(build(cellSwitchHtml(options)), options);
/** Builds and wires a bare switch. Same options as switchHtml plus those of hydrateCellSwitch. */
export const createSwitch = (options = {}) => hydrateCellSwitch(build(switchHtml(options)), options);

/**
 * A switch that saves to a server never waits for it: it flips at once, the last press counts and is sent after the one
 * on its way. `wanted(key)` is what a redraw meanwhile shows (undefined: nothing on its way). `set` rejects only when
 * the last press could not be saved; `wanted` is then already empty, so a redraw puts the switch back.
 */
export function switchSaves() {
  const jobs = new Map();
  return {
    wanted: key => jobs.get(key)?.on,
    async set(key, on, save) {
      const running = jobs.get(key);
      if (running) { running.on = on; return; }
      const job = { on };
      jobs.set(key, job);
      try {
        for (let sent; sent !== job.on;) {
          sent = job.on;
          try { await save(sent); } catch (error) { if (sent === job.on) throw error; }
        }
      } finally { jobs.delete(key); }
    },
  };
}
