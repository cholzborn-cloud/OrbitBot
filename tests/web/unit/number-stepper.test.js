import { afterEach, describe, expect, it, vi } from 'vitest';
import '../../../crates/server/assets/core/tokens.css';
import '../../../crates/server/assets/core/number-stepper.css';
import { createNumberStepper, hydrateNumberStepper, numberStepperHtml } from '../../../crates/server/assets/core/number-stepper.js';

const mount = (options = {}) => { const s = createNumberStepper({ ariaLabel: 'Quantity', locale: 'en-US', ...options }); document.body.append(s.el); return s; };
const inc = s => s.el.querySelector('[data-stepper="increment"]');
const dec = s => s.el.querySelector('[data-stepper="decrement"]');
const shown = s => { const copy = s.el.querySelector('.number-stepper__value').cloneNode(true); copy.querySelectorAll('.is-leaving').forEach(e => e.remove()); return copy.textContent; }; // without digits that are rolling out
const key = (s, k) => s.input.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }));
const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
afterEach(() => { document.body.innerHTML = ''; delete document.documentElement.dataset.motion; });

describe('number stepper: HeroUI anatomy', () => {
  it('renders group, two labelled buttons, the value and a hidden input', () => {
    const s = mount({ defaultValue: 1 });
    expect(s.el.querySelector('.number-stepper__group').getAttribute('role')).toBe('group');
    expect(dec(s).className).toBe('number-stepper__decrement-button number-stepper__decrement-button--md');
    expect(dec(s).getAttribute('aria-label')).toMatch(/Quantity$/);
    expect(inc(s).getAttribute('aria-controls')).toBe(s.input.id);
    expect(shown(s)).toBe('1');
    expect(s.input.value).toBe('1');
    expect(s.input.getAttribute('aria-label')).toBe('Quantity');
    expect(s.input.getBoundingClientRect().width).toBeLessThanOrEqual(1);
    expect([...s.el.querySelector('.number-stepper__group').children].map(c => c.dataset.slot)).toEqual(['number-stepper-decrement-button', 'number-stepper-value', 'number-stepper-increment-button', 'number-stepper-input']);
  });

  it('measures like HeroUI: 92 x 36 group with 32 px buttons on desktop, 104 x 40 with 36 px on touch widths', () => {
    const s = mount({ defaultValue: 1 });
    const desktop = matchMedia('(min-width: 48rem)').matches;
    const group = s.el.querySelector('.number-stepper__group').getBoundingClientRect();
    expect([group.width, group.height]).toEqual(desktop ? [92, 36] : [104, 40]);
    expect(inc(s).getBoundingClientRect().width).toBe(desktop ? 32 : 36);
  });

  it('label and description are wired to the input; reversed puts plus first', () => {
    const s = mount({ label: 'Guests', description: 'Max 10', reversed: true, ariaLabel: '' });
    expect(document.getElementById(s.input.getAttribute('aria-labelledby')).textContent).toBe('Guests');
    expect(document.getElementById(s.input.getAttribute('aria-describedby')).textContent).toBe('Max 10');
    expect(s.el.querySelector('.number-stepper__group').firstElementChild).toBe(inc(s));
  });

  it('escapes text in the string variant', () => {
    const host = document.createElement('div');
    host.innerHTML = numberStepperHtml({ label: '<b>x</b>', locale: 'en-US' });
    expect(host.querySelector('.label').textContent).toBe('<b>x</b>');
  });
});

describe('number stepper: value', () => {
  it('buttons step and report, and switch off at the bounds', () => {
    const onChange = vi.fn();
    const s = mount({ defaultValue: 1, minValue: 1, maxValue: 3, onChange });
    expect(dec(s).disabled).toBe(true);
    expect(dec(s).dataset.disabled).toBe('true');
    inc(s).click();
    expect(onChange).toHaveBeenCalledWith(2, expect.any(Event));
    expect(s.value).toBe(2);
    expect(dec(s).disabled).toBe(false);
    inc(s).click();
    expect(s.value).toBe(3);
    expect(inc(s).disabled).toBe(true);
    expect(s.input.value).toBe('3');
  });

  it('holding a button repeats until release', async () => {
    const s = mount({ defaultValue: 0 });
    inc(s).dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0 }));
    await wait(560);
    inc(s).dispatchEvent(new PointerEvent('pointerup', { bubbles: true }));
    const reached = s.value;
    expect(reached).toBeGreaterThan(2);
    await wait(120);
    expect(s.value).toBe(reached);
  });

  it('keyboard on the input: arrows, Page Up / Down, Home / End', () => {
    const s = mount({ defaultValue: 5, minValue: 0, maxValue: 50 });
    key(s, 'ArrowUp'); expect(s.value).toBe(6);
    key(s, 'ArrowDown'); key(s, 'ArrowDown'); expect(s.value).toBe(4);
    key(s, 'PageUp'); expect(s.value).toBe(14);
    key(s, 'End'); expect(s.value).toBe(50);
    key(s, 'Home'); expect(s.value).toBe(0);
  });

  it('typed text commits on Enter and blur, snapped to the step and clamped', () => {
    const s = mount({ defaultValue: 0, step: 5, minValue: 0, maxValue: 20 });
    s.input.focus();
    s.input.value = '12';
    key(s, 'Enter');
    expect(s.value).toBe(10);
    s.input.value = '99';
    s.input.blur();
    expect(s.value).toBe(20);
    s.input.value = 'abc';
    s.input.dispatchEvent(new FocusEvent('blur'));
    expect(s.value).toBe(20);
    expect(s.input.value).toBe('20');
  });

  it('decimal steps stay exact; currency and percent use Intl formatting', () => {
    const s = mount({ defaultValue: 0.1, step: 0.1 });
    inc(s).click();
    expect(s.value).toBe(0.2);
    inc(s).click();
    expect(s.value).toBe(0.3);
    const money = mount({ defaultValue: 10, step: 0.5, formatOptions: { style: 'currency', currency: 'USD' } });
    expect(shown(money)).toBe('$10.00');
    inc(money).click();
    expect(shown(money)).toBe('$10.50');
    const pct = mount({ defaultValue: 0.5, formatOptions: { style: 'percent' } });
    inc(pct).click();
    expect(pct.value).toBe(0.51);
    expect(shown(pct)).toBe('51%');
  });

  it('controlled: a step only reports; setValue changes it', () => {
    const onChange = vi.fn();
    const s = mount({ value: 5, controlled: true, onChange });
    inc(s).click();
    expect(onChange).toHaveBeenCalledWith(6, expect.any(Event));
    expect(s.value).toBe(5);
    s.setValue(6);
    expect(shown(s)).toBe('6');
  });

  it('disabled turns off buttons and input; renderValue draws custom content', () => {
    const s = mount({ defaultValue: 3, disabled: true, renderValue: n => `${n} items` });
    expect(inc(s).disabled && dec(s).disabled && s.input.disabled).toBe(true);
    expect(shown(s)).toBe('3 items');
    s.setDisabled(false);
    inc(s).click();
    expect(shown(s)).toBe('4 items');
  });

  it('digits roll with motion on and swap instantly with reduced motion', () => {
    document.documentElement.dataset.motion = 'allow';
    const s = mount({ defaultValue: 9 });
    inc(s).click();
    expect(s.el.querySelectorAll('.is-leaving').length).toBeGreaterThan(0);
    document.documentElement.dataset.motion = 'reduce';
    const r = mount({ defaultValue: 1 });
    inc(r).click();
    expect(r.el.querySelectorAll('.is-leaving').length).toBe(0);
    expect(shown(r)).toBe('2');
  });

  it('hydrates server markup; destroy stops it', () => {
    const host = document.createElement('div');
    host.innerHTML = numberStepperHtml({ defaultValue: 2, minValue: 2, maxValue: 4, step: 2, locale: 'de-DE', formatOptions: { minimumFractionDigits: 1 }, ariaLabel: 'N' });
    document.body.append(host);
    const s = hydrateNumberStepper(host.firstElementChild); // everything from the markup
    expect(s.value).toBe(2);
    expect(host.querySelector('[data-stepper="decrement"]').disabled).toBe(true); // min kept
    expect(s.input.value).toBe('2,0');
    host.querySelector('[data-stepper="increment"]').click();
    expect(s.value).toBe(4);
    expect(host.querySelector('[data-stepper="increment"]').disabled).toBe(true); // max kept
    s.destroy();
    host.querySelector('[data-stepper="decrement"]').click();
    expect(s.value).toBe(4);
  });
});
