import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { cellSelectHtml, createCellSelect } from '../../../crates/server/assets/core/cell-select.js';
import { closeAllPopovers } from '../../../crates/server/assets/core/popover.js';

// HeroUI Pro Cell Select: the orbit-dropdown contract (value, change, options, keyboard) plus the HeroUI anatomy and states.
const press = (target, key) => target.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
const OPTIONS = [['a', 'Alpha'], ['b', 'Beta'], ['c', 'Gamma'], ['d', 'Delta']];
const make = (extra = {}) => { const element = createCellSelect({ id: 'cs', options: OPTIONS, value: 'b', label: 'Letter', cellLabel: 'Letter', ...extra }); document.body.append(element); return element; };
const pop = () => document.querySelector('.cell-select__popover:not([data-exiting])');
const rows = () => [...pop().querySelectorAll('[role="option"]')];

beforeAll(() => {
  document.documentElement.dataset.motion = 'reduce'; // closing removes the popover at once
  const style = document.createElement('style');
  style.textContent = '.popover{position:fixed}.list-box-item{display:flex;height:24px}.cell-select__trigger{display:flex;width:240px;height:36px}';
  document.head.append(style);
});
afterEach(() => { closeAllPopovers(); document.body.innerHTML = ''; });

describe('cell select: anatomy', () => {
  it('renders the HeroUI parts, slots and ARIA', () => {
    const element = make();
    expect(element.classList.contains('cell-select')).toBe(true);
    expect(element.dataset.slot).toBe('cell-select');
    const trigger = element.trigger;
    expect(trigger.className).toContain('cell-select__trigger cell-select__trigger--default');
    expect(trigger.getAttribute('aria-haspopup')).toBe('listbox');
    expect(trigger.getAttribute('aria-expanded')).toBe('false');
    expect(trigger.getAttribute('aria-label')).toBe('Letter');
    expect(element.querySelector('.cell-select__label').textContent).toBe('Letter');
    expect(element.querySelector('.cell-select__value').textContent).toBe('Beta');
    expect(element.querySelector('svg.cell-select__indicator')).not.toBeNull();
  });

  it('has the secondary variant, no indicator, a custom value and escapes labels', () => {
    const element = make({ variant: 'secondary', indicator: false, options: [{ value: 'x', label: '<b>bold</b>', extra: 7 }], value: 'x', renderValue: ([option]) => `<i>${option.extra}</i>` });
    expect(element.trigger.classList.contains('cell-select__trigger--secondary')).toBe(true);
    expect(element.querySelector('.cell-select__indicator')).toBeNull();
    expect(element.querySelector('.cell-select__value i').textContent).toBe('7');
    element.open();
    expect(rows()[0].querySelector('b')).toBeNull();
    expect(rows()[0].textContent).toContain('<b>bold</b>');
  });
});

describe('cell select: the orbit-dropdown contract', () => {
  it('reads <option> children from markup and keeps id and class', () => {
    document.body.innerHTML = cellSelectHtml({ id: 'x', className: 'st-choice', label: 'Pick', options: [['1', 'One'], ['2', 'Two']], value: '2' });
    const element = document.querySelector('#x');
    expect(element.tagName).toBe('ORBIT-CELL-SELECT');
    expect(element.classList.contains('st-choice')).toBe(true);
    expect(element.value).toBe('2');
    expect(element.options).toEqual([{ value: '1', label: 'One' }, { value: '2', label: 'Two' }]);
    expect(element.querySelector('select, option')).toBeNull();
  });

  it('falls back to the first option, gives "" for an unknown value and replaces options', () => {
    const element = make({ value: 'zzz' });
    expect(element.value).toBe('a');
    element.value = 'nope';
    expect(element.value).toBe('');
    element.setOptions([{ value: 'q', label: 'Q' }, ['r', 'R']], 'r');
    expect(element.value).toBe('r');
    expect(element.querySelector('.cell-select__value').textContent).toBe('R');
    element.setOptions([['s', 'S']], 'missing');
    expect(element.value).toBe('s');
  });

  it('shows a placeholder when empty', () => {
    const element = make({ value: '', placeholder: 'Choose' });
    expect(element.value).toBe('');
    const value = element.querySelector('.cell-select__value');
    expect(value.textContent).toBe('Choose');
    expect(value.dataset.placeholder).toBe('true');
  });

  it('fires a bubbling change and onChange only on a real change', () => {
    const onChange = vi.fn(), bubbled = vi.fn();
    const element = make({ onChange });
    document.body.addEventListener('change', bubbled);
    element.open();
    rows()[1].click(); // the chosen one again
    expect(onChange).not.toHaveBeenCalled();
    element.open();
    rows()[2].click();
    expect(element.value).toBe('c');
    expect(onChange).toHaveBeenCalledWith('c', element);
    expect(bubbled).toHaveBeenCalledTimes(1);
    expect(pop()).toBeNull();
    document.body.removeEventListener('change', bubbled);
  });
});

describe('cell select: states', () => {
  it('sets data-open and aria-expanded while open and clears them on close', () => {
    const element = make();
    element.trigger.click();
    expect(element.isOpen).toBe(true);
    expect(element.trigger.getAttribute('aria-expanded')).toBe('true');
    expect(element.trigger.dataset.open).toBe('true');
    expect(element.querySelector('.cell-select__indicator').dataset.open).toBe('true');
    expect(pop().querySelector('[role="listbox"]').getAttribute('aria-label')).toBe('Letter');
    expect(rows()[1].getAttribute('aria-selected')).toBe('true');
    element.trigger.click();
    expect(element.isOpen).toBe(false);
    expect(element.trigger.dataset.open).toBeUndefined();
    expect(element.trigger.getAttribute('aria-expanded')).toBe('false');
  });

  it('does not open when disabled, invalid sets data-invalid, a disabled option cannot be chosen', () => {
    const element = make({ disabled: true });
    element.trigger.click();
    expect(pop()).toBeNull();
    expect(element.trigger.disabled).toBe(true);
    element.disabled = false;
    element.setAttribute('invalid', '');
    expect(element.dataset.invalid).toBe('true');
    expect(element.trigger.getAttribute('aria-invalid')).toBe('true');
    element.setOptions([['a', 'A'], { value: 'b', label: 'B', disabled: true }], 'a');
    element.open();
    expect(rows()[1].dataset.disabled).toBe('true');
    rows()[1].click();
    expect(element.value).toBe('a');
  });

  it('closes its popover when removed from the page', () => {
    const element = make();
    element.open();
    element.remove();
    expect(pop()).toBeNull();
  });
});

describe('cell select: keyboard', () => {
  it('ArrowDown opens on the chosen row; arrows, End and Enter choose; focus returns', () => {
    const element = make();
    element.trigger.focus();
    press(element.trigger, 'ArrowDown');
    expect(document.activeElement.textContent).toBe('Beta');
    press(document.activeElement, 'ArrowDown');
    expect(document.activeElement.textContent).toBe('Gamma');
    press(document.activeElement, 'End');
    expect(document.activeElement.textContent).toBe('Delta');
    press(document.activeElement, 'Enter');
    expect(element.value).toBe('d');
    expect(document.activeElement).toBe(element.trigger);
  });

  it('Escape closes without a change; type-ahead and ArrowRight change a closed select', () => {
    const element = make();
    element.trigger.focus();
    press(element.trigger, 'ArrowDown');
    press(document.activeElement, 'Escape');
    expect(pop()).toBeNull();
    expect(element.value).toBe('b');
    expect(document.activeElement).toBe(element.trigger);
    press(element.trigger, 'g');
    expect(element.value).toBe('c');
    press(element.trigger, 'ArrowRight');
    expect(element.value).toBe('d');
    press(element.trigger, 'ArrowLeft');
    expect(element.value).toBe('c');
  });

  it('ArrowUp opens on the last row when nothing is chosen', () => {
    const element = make({ value: '', placeholder: 'Pick' });
    element.trigger.focus();
    press(element.trigger, 'ArrowUp');
    expect(document.activeElement.textContent).toBe('Delta');
  });
});
