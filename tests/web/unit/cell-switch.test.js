import { afterEach, describe, expect, it, vi } from 'vitest';
import '../../../crates/server/assets/core/tokens.css';
import '../../../crates/server/assets/core/cell-switch.css';
import { cellSwitchHtml, createCellSwitch, createSwitch, hydrateCellSwitch } from '../../../crates/server/assets/core/cell-switch.js';

const mount = (options = {}) => { const cell = createCellSwitch({ label: 'Sound', ...options }); document.body.append(cell.el); return cell; };
const trigger = cell => cell.el.querySelector('.cell-switch__trigger');
afterEach(() => { document.body.innerHTML = ''; });

describe('cell switch: HeroUI anatomy', () => {
  it('renders the row as a label around a hidden native switch named by the label only', () => {
    const cell = mount({ description: 'Plays a soft sound.' });
    expect(cell.el.className).toBe('switch switch--md cell-switch');
    expect(trigger(cell).tagName).toBe('LABEL');
    expect(trigger(cell).className).toBe('switch__content cell-switch__trigger cell-switch__trigger--default');
    expect(cell.input.type).toBe('checkbox');
    expect(cell.input.getAttribute('role')).toBe('switch');
    expect(cell.input.getBoundingClientRect().width).toBeLessThanOrEqual(1);
    const name = document.getElementById(cell.input.getAttribute('aria-labelledby'));
    expect(name.textContent).toBe('Sound');
    expect(document.getElementById(cell.input.getAttribute('aria-describedby')).textContent).toBe('Plays a soft sound.');
    expect(cell.el.querySelector('.switch__control .switch__thumb')).not.toBeNull();
  });

  it('measures like HeroUI: 36 px row, 40 x 20 control, 22 x 16 thumb', () => {
    const cell = mount();
    cell.el.style.width = '252px';
    expect(trigger(cell).getBoundingClientRect().height).toBe(36);
    const control = cell.el.querySelector('.switch__control').getBoundingClientRect();
    expect([control.width, control.height]).toEqual([40, 20]);
    const thumb = cell.el.querySelector('.switch__thumb').getBoundingClientRect();
    expect([thumb.width, thumb.height]).toEqual([22, 16]);
  });

  it('secondary variant classes and escaping in the string variant', () => {
    const host = document.createElement('div');
    host.innerHTML = cellSwitchHtml({ label: '<i>x</i>', variant: 'secondary', inputAttrs: { 'data-toggle': 'sound' } });
    expect(host.querySelector('.cell-switch--secondary .cell-switch__trigger--secondary .cell-switch__control--secondary')).not.toBeNull();
    expect(host.querySelector('.cell-switch__label').textContent).toBe('<i>x</i>');
    expect(host.querySelector('input').dataset.toggle).toBe('sound');
  });

  it('the string variant shows the selected look from CSS alone (checked input)', () => {
    const host = document.createElement('div');
    host.innerHTML = cellSwitchHtml({ label: 'A' });
    document.body.append(host);
    const thumb = host.querySelector('.switch__thumb');
    thumb.style.transition = 'none';
    const before = thumb.getBoundingClientRect().left;
    host.querySelector('input').checked = true;
    expect(thumb.getBoundingClientRect().left).toBeGreaterThan(before);
  });
});

describe('cell switch: behaviour', () => {
  it('a click anywhere in the row toggles and reports', () => {
    const onChange = vi.fn();
    const cell = mount({ onChange });
    cell.el.querySelector('.cell-switch__label').click();
    expect(onChange).toHaveBeenCalledWith(true, expect.any(Event));
    expect(cell.selected).toBe(true);
    expect(cell.el.dataset.selected).toBe('true');
    expect(trigger(cell).dataset.selected).toBe('true');
    trigger(cell).click();
    expect(onChange).toHaveBeenLastCalledWith(false, expect.any(Event));
    expect(cell.el.hasAttribute('data-selected')).toBe(false);
  });

  it('disabled does not toggle and carries data-disabled on root and trigger', () => {
    const onChange = vi.fn();
    const cell = mount({ disabled: true, onChange });
    trigger(cell).click();
    expect(onChange).not.toHaveBeenCalled();
    expect(cell.el.dataset.disabled).toBe('true');
    expect(trigger(cell).dataset.disabled).toBe('true');
    expect(getComputedStyle(trigger(cell)).pointerEvents).toBe('none');
    cell.setDisabled(false);
    expect(cell.el.hasAttribute('data-disabled')).toBe(false);
  });

  it('controlled: a toggle only reports; setSelected changes it', () => {
    const onChange = vi.fn();
    const cell = mount({ selected: true, controlled: true, onChange });
    trigger(cell).click();
    expect(onChange).toHaveBeenCalledWith(false, expect.any(Event));
    expect(cell.selected).toBe(true);
    cell.setSelected(false);
    expect(cell.selected).toBe(false);
    expect(cell.el.hasAttribute('data-selected')).toBe(false);
  });

  it('keyboard focus marks the trigger focus-visible, pointer hover and press are mirrored', () => {
    const cell = mount();
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab' }));
    cell.input.focus();
    expect(trigger(cell).dataset.focusVisible).toBe('true');
    cell.input.blur();
    expect(trigger(cell).hasAttribute('data-focus-visible')).toBe(false);
    trigger(cell).dispatchEvent(new PointerEvent('pointerenter', { pointerType: 'mouse' }));
    expect(trigger(cell).dataset.hovered).toBe('true');
    cell.input.dispatchEvent(new KeyboardEvent('keydown', { key: ' ', bubbles: true }));
    expect(trigger(cell).dataset.pressed).toBe('true');
  });

  it('destroy stops reporting; hydrate wires server markup', () => {
    const onChange = vi.fn();
    const cell = mount({ onChange });
    cell.destroy();
    trigger(cell).click();
    expect(onChange).not.toHaveBeenCalled();
    const host = document.createElement('div');
    host.innerHTML = cellSwitchHtml({ label: 'B', selected: true });
    document.body.append(host);
    const wired = hydrateCellSwitch(host.firstElementChild, { onChange });
    expect(wired.selected).toBe(true);
    host.querySelector('label').click();
    expect(onChange).toHaveBeenCalledWith(false, expect.any(Event));
  });

  it('bare switch: sizes and a visible label', () => {
    const sw = createSwitch({ size: 'sm', label: 'Small' });
    document.body.append(sw.el);
    expect(sw.el.className).toBe('switch switch--sm');
    const control = sw.el.querySelector('.switch__control').getBoundingClientRect();
    expect([control.width, control.height]).toEqual([32, 16]);
    sw.el.querySelector('.label').click();
    expect(sw.selected).toBe(true);
  });
});
