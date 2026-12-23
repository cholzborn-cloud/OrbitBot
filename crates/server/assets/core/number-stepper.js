// Number Stepper (HeroUI Pro, ADR 19): a number with minus and plus buttons, bounds, step and
// formatting. Plain rebuild of <NumberStepper> / .Group / .DecrementButton / .Value / .IncrementButton
// on React Aria's NumberField: a visually hidden text input holds the value for screen readers and
// typing (arrows, Page Up / Down, Home / End, Enter), the buttons repeat while held. The value rolls
// digit by digit like Number Flow (no dependency, Web Animations, off with reduced motion).
//
//   const guests = createNumberStepper({ label: 'Guests', defaultValue: 1, minValue: 1, maxValue: 10, onChange: n => … });
//   host.append(guests.el);
//
// Template strings: numberStepperHtml(options) gives the same markup; hydrateNumberStepper(root, options) wires it.
import { esc, reducedMotion } from './ui.js';
import { t } from './i18n.js';
import { svg } from './icons.js';
import { pressStates } from './popover.js';

let uid = 0;
const SIZES = ['sm', 'md', 'lg'];
const attrs = (object = {}) => Object.entries(object).filter(([, v]) => v !== false && v != null).map(([k, v]) => (v === true ? ` ${esc(k)}` : ` ${esc(k)}="${esc(v)}"`)).join('');
const finite = value => (value == null || value === '' || Number.isNaN(Number(value)) ? null : Number(value));
const decimals = value => { const s = String(value); return s.includes('e-') ? Number(s.split('e-')[1]) : (s.split('.')[1] || '').length; };
const localeOf = locale => locale || document.documentElement.lang || undefined;

/** Step, bounds and format of one stepper; percent formats step in hundredths like React Aria. */
function config({ minValue, maxValue, step, formatOptions, locale } = {}) {
  const min = finite(minValue), max = finite(maxValue);
  const stepValue = finite(step) ?? (formatOptions?.style === 'percent' ? 0.01 : 1);
  const format = new Intl.NumberFormat(localeOf(locale), formatOptions);
  const precision = Math.max(decimals(stepValue), min == null ? 0 : decimals(min));
  const round = value => Number(value.toFixed(Math.min(20, precision)));
  /** Snap to the step grid from min (React Aria snapValueToStep), then clamp into the bounds. */
  const snap = value => {
    const base = min ?? 0;
    const remainder = (value - base) % stepValue;
    let snapped = Math.abs(remainder) * 2 >= stepValue ? value + Math.sign(remainder) * (stepValue - Math.abs(remainder)) : value - remainder;
    snapped = round(snapped);
    if (min != null && snapped < min) snapped = min;
    if (max != null && snapped > max) snapped = round(base + Math.floor(round((max - base) / stepValue)) * stepValue);
    return snapped;
  };
  return { min, max, step: stepValue, format, snap, round };
}

/** The formatted value split into characters with keys that stay put when the value changes (digits keyed by place). */
function keyed(format, value) {
  const parts = format.formatToParts(value);
  const integer = parts.filter(part => part.type === 'integer' || part.type === 'group').map(part => part.value).join('');
  let place = [...integer].filter(ch => /\d/.test(ch)).length;
  let fraction = 0;
  const seen = {};
  const out = [];
  let integerDone = false;
  for (const part of parts) {
    if (part.type === 'integer' || part.type === 'group') {
      if (integerDone) continue;
      integerDone = true;
      for (const ch of integer) {
        if (/\d/.test(ch)) { place -= 1; out.push({ key: `i${place}`, ch, digit: true }); } else out.push({ key: `g${place}`, ch, digit: false });
      }
    } else if (part.type === 'fraction') {
      for (const ch of part.value) out.push({ key: `f${fraction++}`, ch, digit: true });
    } else {
      seen[part.type] = (seen[part.type] || 0) + 1;
      out.push({ key: `${part.type}${seen[part.type]}`, ch: part.value, digit: false });
    }
  }
  return out;
}

const glyph = text => { const inner = document.createElement('span'); inner.textContent = text; return inner; };
const SPIN = { duration: 900, easing: 'cubic-bezier(.23, 1, .32, 1)' }; // --ease-out-quint; Number Flow's spring has no overshoot either
const FADE = { duration: 450, easing: 'ease-out' };

/** Draws `value` into the value element; changed digits roll in the direction of `trend` (+1 up, -1 down). */
function paint(el, format, value, trend, animate) {
  const old = new Map([...el.children].map(child => [child.dataset.k, child]));
  const next = keyed(format, value).map(({ key, ch, digit }) => {
    const before = old.get(key);
    if (before && before.dataset.ch === ch) { old.delete(key); return before; }
    const slot = document.createElement('span');
    slot.dataset.k = key;
    slot.dataset.ch = ch;
    const inner = glyph(ch);
    slot.append(inner);
    if (animate && before && digit && trend) {
      const leaving = glyph(before.dataset.ch);
      leaving.className = 'is-leaving';
      slot.append(leaving);
      inner.animate([{ transform: `translateY(${trend * 100}%)`, opacity: 0 }, { transform: 'none', opacity: 1 }], SPIN);
      leaving.animate([{ transform: 'none', opacity: 1 }, { transform: `translateY(${-trend * 100}%)`, opacity: 0 }], { ...SPIN, fill: 'forwards' }).onfinish = () => leaving.remove();
    } else if (animate) inner.animate([{ opacity: 0 }, { opacity: 1 }], FADE);
    return slot;
  });
  el.replaceChildren(...next);
}

export const stepIcon = (kind, size = 16) => svg(kind === 'decrement' ? 'minus' : 'plus', size);

const BUTTON = (kind, sz, custom, icon, label, disabled, inputId) => {
  const cls = custom?.className || `number-stepper__${kind}-button number-stepper__${kind}-button--${sz}`;
  const slot = custom?.className ? 'button' : `number-stepper-${kind}-button`;
  const content = custom?.content ?? (icon || stepIcon(kind));
  return `<button type="button" class="${esc(cls)}" data-slot="${slot}" data-stepper="${kind}" aria-label="${esc(custom?.ariaLabel || label)}" aria-controls="${esc(inputId)}"${disabled ? ' disabled data-disabled="true"' : ''}${attrs(custom?.attrs)}>${custom?.className?.includes('button') ? '<span class="pressable-feedback__highlight" aria-hidden="true"></span>' : ''}${content}</button>`;
};

/** What the value element shows: the field's value and format, or the displayValue / displayFormat overrides. */
function display(options, c, value) {
  const override = finite(options.displayValue);
  const formatOptions = options.displayFormat || options.formatOptions;
  return { value: override ?? value, formatOptions, format: options.displayFormat ? new Intl.NumberFormat(localeOf(options.locale), options.displayFormat) : c.format };
}

/**
 * The stepper as an HTML string. Options:
 *   value | defaultValue, minValue, maxValue, step, formatOptions (Intl.NumberFormat), locale, size 'sm'|'md'|'lg',
 *   disabled, label, description, ariaLabel (when there is no visible label), reversed (plus first),
 *   decrementIcon / incrementIcon (svg markup), decrementButton / incrementButton ({ className, content, ariaLabel, attrs }:
 *   e.g. a HeroUI .button instead of the round surface button), renderValue(value, formatted, formatOptions) → html (no roll),
 *   displayValue / displayFormat (NumberStepper.Value `value` / `format`: show another number or format than the field's),
 *   name (form field), id (of the input), className, groupClassName, groupAttrs, valueAttrs, attrs (on the root).
 */
export function numberStepperHtml(options = {}) {
  const { value, defaultValue, size = 'md', disabled = false, label = '', description = '', ariaLabel = '', reversed = false, decrementIcon = '', incrementIcon = '',
    decrementButton = null, incrementButton = null, renderValue = null, name = '', id = '', className = '', groupClassName = '', groupAttrs = {}, valueAttrs = {}, attrs: rootAttrs = {} } = options;
  const sz = SIZES.includes(size) ? size : 'md';
  const c = config(options);
  const start = c.snap(finite(value ?? defaultValue) ?? c.min ?? 0);
  const key = ++uid;
  const inputId = id || `number-stepper-${key}`;
  const labelId = `${inputId}-label`, descriptionId = `${inputId}-description`;
  const fieldName = label || ariaLabel;
  const formatted = c.format.format(start);
  const dec = BUTTON('decrement', sz, decrementButton, decrementIcon, `${t('Verringern', 'Decrease')}${fieldName ? ` ${fieldName}` : ''}`, disabled || (c.min != null && start <= c.min), inputId);
  const inc = BUTTON('increment', sz, incrementButton, incrementIcon, `${t('Erhöhen', 'Increase')}${fieldName ? ` ${fieldName}` : ''}`, disabled || (c.max != null && start >= c.max), inputId);
  const view = display(options, c, start);
  const shown = renderValue ? renderValue(view.value, view.format.format(view.value), view.formatOptions) : keyed(view.format, view.value).map(({ key: k, ch }) => `<span data-k="${esc(k)}" data-ch="${esc(ch)}"><span>${esc(ch)}</span></span>`).join('');
  const valueEl = `<span class="number-stepper__value number-stepper__value--${sz}" data-slot="number-stepper-value"${renderValue ? ' data-custom="true"' : ''} aria-hidden="true"${attrs(valueAttrs)}>${shown}</span>`;
  const inputEl = `<input class="number-stepper__input" data-slot="number-stepper-input" id="${esc(inputId)}" type="text" inputmode="${c.step % 1 || c.min < 0 ? 'decimal' : 'numeric'}" autocomplete="off" autocorrect="off" spellcheck="false" aria-roledescription="${esc(t('Zahlenfeld', 'Number field'))}" value="${esc(formatted)}"${name ? ` name="${esc(name)}"` : ''}${label ? ` aria-labelledby="${esc(labelId)}"` : ariaLabel ? ` aria-label="${esc(ariaLabel)}"` : ''}${description ? ` aria-describedby="${esc(descriptionId)}"` : ''}${disabled ? ' disabled aria-disabled="true" data-disabled="true"' : ''}>`;
  // Bounds, step and format ride along on the root, so hydrateNumberStepper(root, { onChange }) needs nothing else.
  const built = attrs({ 'data-min': c.min, 'data-max': c.max, 'data-step': options.step, 'data-locale': options.locale, 'data-format': options.formatOptions ? JSON.stringify(options.formatOptions) : null,
    'data-display-value': finite(options.displayValue), 'data-display-format': options.displayFormat ? JSON.stringify(options.displayFormat) : null });
  return `<div class="number-stepper${className ? ` ${esc(className)}` : ''}" data-slot="number-stepper" data-value="${start}"${built}${disabled ? ' data-disabled="true"' : ''}${attrs(rootAttrs)}>`
    + `${label ? `<label class="label" data-slot="label" id="${esc(labelId)}" for="${esc(inputId)}">${esc(label)}</label>` : ''}`
    + `<div class="number-stepper__group number-stepper__group--${sz}${groupClassName ? ` ${esc(groupClassName)}` : ''}" role="group" data-slot="number-stepper-group"${label ? ` aria-labelledby="${esc(labelId)}"` : ''}${disabled ? ' aria-disabled="true" data-disabled="true"' : ''}${attrs(groupAttrs)}>`
    + `${reversed ? inc : dec}${valueEl}${reversed ? dec : inc}${inputEl}</div>`
    + `${description ? `<span class="description" data-slot="description" id="${esc(descriptionId)}">${esc(description)}</span>` : ''}</div>`;
}

/**
 * Wires a stepper root. Bounds, step, locale and format come from the markup (numberStepperHtml writes them);
 * options: onChange(value, event), controlled (true: a change only reports, the owner calls setValue), and
 * renderValue again if the markup was built with one (a function cannot ride in the markup). displayValue /
 * displayFormat ride in the markup too; pass displayValue again to change it later with setValue. Returns
 * { el, input, get value, setValue(n), setDisabled(bool), destroy() }.
 */
export function hydrateNumberStepper(el, given = {}) {
  const d = el.dataset;
  const options = { minValue: d.min, maxValue: d.max, step: d.step, locale: d.locale, formatOptions: d.format ? JSON.parse(d.format) : undefined,
    displayValue: d.displayValue, displayFormat: d.displayFormat ? JSON.parse(d.displayFormat) : undefined, ...given };
  const { onChange, controlled = false, renderValue = null } = options;
  const c = config(options);
  const group = el.querySelector('.number-stepper__group');
  const input = el.querySelector('.number-stepper__input');
  const valueEl = el.querySelector('.number-stepper__value');
  const dec = el.querySelector('[data-stepper="decrement"]');
  const inc = el.querySelector('[data-stepper="increment"]');
  let value = finite(el.dataset.value) ?? c.min ?? 0;
  let disabled = el.dataset.disabled === 'true';
  let timer = 0;
  const cleanups = [dec, inc].map(pressStates);
  const decimalSign = c.format.formatToParts(1.1).find(part => part.type === 'decimal')?.value || '.';

  const setButton = (button, off) => { button.disabled = off; if (off) button.dataset.disabled = 'true'; else button.removeAttribute('data-disabled'); };
  function draw(previous) {
    const formatted = c.format.format(value);
    el.dataset.value = String(value);
    input.value = formatted;
    setButton(dec, disabled || (c.min != null && value <= c.min));
    setButton(inc, disabled || (c.max != null && value >= c.max));
    const view = display(options, c, value);
    if (renderValue) { valueEl.innerHTML = renderValue(view.value, view.format.format(view.value), view.formatOptions); return; }
    const before = previous == null ? null : display(options, c, previous).value;
    const animate = before != null && before !== view.value && !reducedMotion() && !el.closest('[data-reduce-motion="true"]');
    paint(valueEl, view.format, view.value, Math.sign(view.value - (before ?? view.value)), animate);
  }
  function commit(next, event) {
    if (next == null || Number.isNaN(next)) { draw(); return false; }
    const snapped = c.snap(next);
    if (snapped === value) { draw(); return false; }
    const previous = value;
    if (!controlled) { value = snapped; draw(previous); }
    onChange?.(snapped, event);
    return true;
  }
  const stepBy = (count, event) => commit(c.round(value + count * c.step), event);
  const parse = text => {
    const clean = String(text).replace(new RegExp(`[^0-9\\-${decimalSign === '.' ? '\\.' : decimalSign}]`, 'g'), '').replace(decimalSign, '.');
    const number = parseFloat(clean);
    if (Number.isNaN(number)) return null;
    return options.formatOptions?.style === 'percent' ? number / 100 : number;
  };

  // Buttons: a press steps once, holding repeats (React Aria: after 400 ms, then every 60 ms). Keyboard clicks step once.
  const stop = () => { clearTimeout(timer); timer = 0; };
  const hold = (dir, event, delay) => { if (!stepBy(dir, event)) { stop(); return; } timer = setTimeout(() => hold(dir, event, 60), delay); };
  const onPointerDown = event => {
    const button = event.target.closest('[data-stepper]');
    if (!button || event.button !== 0 || button.disabled) return;
    stop();
    hold(button === inc ? 1 : -1, event, 400);
  };
  const onClick = event => {
    const button = event.target.closest('[data-stepper]');
    if (!button || event.detail !== 0 || button.disabled) return; // pointer presses were handled on pointerdown
    stepBy(button === inc ? 1 : -1, event);
  };
  const onKey = event => {
    const moves = { ArrowUp: 1, ArrowDown: -1, PageUp: 10, PageDown: -10 }; // Page keys: a bigger step (APG spinbutton)
    if (event.key in moves) { event.preventDefault(); stepBy(moves[event.key], event); }
    else if (event.key === 'Home' && c.min != null) { event.preventDefault(); commit(c.min, event); }
    else if (event.key === 'End' && c.max != null) { event.preventDefault(); commit(c.max, event); }
    else if (event.key === 'Enter') { commit(parse(input.value), event); input.value = c.format.format(value); }
  };
  const onBlur = event => { commit(parse(input.value), event); input.value = c.format.format(value); };
  group.addEventListener('pointerdown', onPointerDown);
  for (const type of ['pointerup', 'pointerleave', 'pointercancel']) group.addEventListener(type, stop);
  group.addEventListener('click', onClick);
  input.addEventListener('keydown', onKey);
  input.addEventListener('blur', onBlur);
  draw();

  return {
    el,
    input,
    get value() { return value; },
    setValue(next) { const previous = value; value = c.snap(finite(next) ?? value); draw(previous); },
    setDisabled(on) {
      disabled = !!on;
      for (const node of [el, group, input]) { if (disabled) node.dataset.disabled = 'true'; else node.removeAttribute('data-disabled'); }
      if (disabled) group.setAttribute('aria-disabled', 'true'); else group.removeAttribute('aria-disabled');
      input.disabled = disabled;
      draw();
    },
    destroy() {
      stop();
      cleanups.forEach(fn => fn());
      group.removeEventListener('pointerdown', onPointerDown);
      for (const type of ['pointerup', 'pointerleave', 'pointercancel']) group.removeEventListener(type, stop);
      group.removeEventListener('click', onClick);
      input.removeEventListener('keydown', onKey);
      input.removeEventListener('blur', onBlur);
    },
  };
}

/** Builds and wires a number stepper. Same options as numberStepperHtml plus those of hydrateNumberStepper. */
export function createNumberStepper(options = {}) {
  const tpl = document.createElement('template');
  tpl.innerHTML = numberStepperHtml(options);
  return hydrateNumberStepper(tpl.content.firstElementChild, options);
}
