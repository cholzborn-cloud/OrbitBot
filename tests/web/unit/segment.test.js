import { afterEach, describe, expect, it, vi } from 'vitest';
import '../../../crates/server/assets/core/tokens.css';
import '../../../crates/server/assets/core/segment.css';
import { createSegment, hydrateSegment, segmentHtml } from '../../../crates/server/assets/core/segment.js';

const ITEMS = [{ id: 'day', label: 'Day' }, { id: 'week', label: 'Week' }, { id: 'month', label: 'Month', disabled: true }, { id: 'year', label: 'Year' }];
const press = (target, key) => target.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
const mount = (options = {}) => { const seg = createSegment({ items: ITEMS, defaultSelectedKey: 'day', label: 'Range', ...options }); document.body.append(seg.el); return seg; };
const item = (seg, key) => seg.el.querySelector(`[data-key="${key}"]`);
afterEach(() => { document.body.innerHTML = ''; });

describe('segment: HeroUI anatomy and states', () => {
  it('renders a labelled radiogroup with one selected radio that holds the indicator and is the only Tab stop', () => {
    const seg = mount();
    expect(seg.el.getAttribute('role')).toBe('radiogroup');
    expect(seg.el.getAttribute('aria-label')).toBe('Range');
    expect(seg.el.className).toBe('segment segment--md');
    const radios = [...seg.el.querySelectorAll('[role="radio"]')];
    expect(radios.map(r => r.getAttribute('aria-checked'))).toEqual(['true', 'false', 'false', 'false']);
    expect(item(seg, 'day').dataset.selected).toBe('true');
    expect(item(seg, 'day').querySelector('.segment__indicator')).not.toBeNull();
    expect(seg.el.querySelectorAll('.segment__indicator').length).toBe(1);
    expect(radios.map(r => r.tabIndex)).toEqual([0, -1, -1, -1]);
    expect(item(seg, 'month').disabled).toBe(true);
    expect(item(seg, 'month').dataset.disabled).toBe('true');
  });

  it('applies size and ghost classes to root, items and indicator', () => {
    const seg = mount({ size: 'sm', variant: 'ghost' });
    expect(seg.el.classList.contains('segment--sm')).toBe(true);
    expect(seg.el.classList.contains('segment--ghost')).toBe(true);
    expect(item(seg, 'week').className).toBe('segment__item segment__item--sm segment__item--ghost');
    expect(seg.el.querySelector('.segment__indicator--ghost')).not.toBeNull();
    const box = item(seg, 'week').getBoundingClientRect();
    expect(box.height).toBe(28);
  });

  it('escapes labels and keeps extra attributes for delegated app handlers', () => {
    const html = segmentHtml({ items: [{ id: 'a"b', label: '<b>x</b>', attrs: { 'data-setting': 'usage' } }], defaultSelectedKey: 'a"b' });
    const host = document.createElement('div'); host.innerHTML = html;
    const button = host.querySelector('.segment__item');
    expect(button.textContent).toBe('<b>x</b>');
    expect(button.dataset.key).toBe('a"b');
    expect(button.dataset.setting).toBe('usage');
  });

  it('separators sit inside the items and hide next to the selection', () => {
    const seg = mount({ separators: true });
    expect(seg.el.querySelectorAll('.segment__item > .segment__separator').length).toBe(4);
    expect(getComputedStyle(item(seg, 'day').querySelector('.segment__separator')).display).toBe('none');
    expect(getComputedStyle(item(seg, 'week').querySelector('.segment__separator')).opacity).toBe('0');
    expect(getComputedStyle(item(seg, 'year').querySelector('.segment__separator')).opacity).toBe('1');
  });
});

describe('segment: selection', () => {
  it('a click selects, moves the indicator and reports the key once', () => {
    const onSelectionChange = vi.fn();
    const seg = mount({ onSelectionChange });
    item(seg, 'week').click();
    expect(onSelectionChange).toHaveBeenCalledWith('week', expect.any(Event));
    expect(seg.selectedKey).toBe('week');
    expect(item(seg, 'week').querySelector('.segment__indicator')).not.toBeNull();
    expect(item(seg, 'day').hasAttribute('data-selected')).toBe(false);
    expect(item(seg, 'day').getAttribute('aria-checked')).toBe('false');
    item(seg, 'week').click(); // already selected: no second report
    expect(onSelectionChange).toHaveBeenCalledTimes(1);
  });

  it('disabled items and a disabled group do not select', () => {
    const onSelectionChange = vi.fn();
    const seg = mount({ onSelectionChange });
    item(seg, 'month').dispatchEvent(new MouseEvent('click', { bubbles: true }));
    expect(seg.selectedKey).toBe('day');
    seg.setDisabled(true);
    expect(seg.el.dataset.disabled).toBe('true');
    expect([...seg.el.querySelectorAll('.segment__item')].every(b => b.disabled)).toBe(true);
    item(seg, 'week').dispatchEvent(new MouseEvent('click', { bubbles: true }));
    expect(onSelectionChange).not.toHaveBeenCalled();
    seg.setDisabled(false);
    expect(item(seg, 'week').disabled).toBe(false);
    expect(item(seg, 'month').disabled).toBe(true); // its own disabled state stays
  });

  it('controlled: a click only reports; setSelectedKey changes it', () => {
    const onSelectionChange = vi.fn();
    const seg = mount({ controlled: true, onSelectionChange });
    item(seg, 'year').click();
    expect(onSelectionChange).toHaveBeenCalledWith('year', expect.any(Event));
    expect(seg.selectedKey).toBe('day');
    seg.setSelectedKey('year');
    expect(seg.selectedKey).toBe('year');
    expect(item(seg, 'year').tabIndex).toBe(0);
  });

  it('render functions redraw the old and the new item', () => {
    const items = ['a', 'b'].map(id => ({ id, render: ({ isSelected }) => `<i>${id}${isSelected ? ' on' : ''}</i>` }));
    const seg = mount({ items, defaultSelectedKey: 'a' });
    expect(item(seg, 'a').textContent).toBe('a on');
    item(seg, 'b').click();
    expect(item(seg, 'a').textContent).toBe('a');
    expect(item(seg, 'b').textContent).toBe('b on');
    expect(item(seg, 'b').querySelector('.segment__indicator')).not.toBeNull();
  });

  it('the indicator glides from the old item (FLIP) and lands at 100 % of the new one', () => {
    document.documentElement.dataset.motion = 'allow';
    const seg = mount();
    item(seg, 'year').click();
    const indicator = seg.el.querySelector('.segment__indicator');
    expect(indicator.parentElement).toBe(item(seg, 'year'));
    expect(indicator.style.translate).toBe('');
    expect(getComputedStyle(indicator).transitionProperty).toContain('translate');
    delete document.documentElement.dataset.motion;
  });
});

describe('segment: keyboard (WAI-ARIA radio group)', () => {
  it('arrows move focus and select, skip disabled items, wrap, and stop the app-wide handler', () => {
    const outer = vi.fn();
    document.addEventListener('keydown', outer);
    const seg = mount();
    item(seg, 'day').focus();
    press(item(seg, 'day'), 'ArrowRight');
    expect(document.activeElement).toBe(item(seg, 'week'));
    expect(seg.selectedKey).toBe('week');
    press(item(seg, 'week'), 'ArrowDown');
    expect(seg.selectedKey).toBe('year'); // month is disabled
    press(item(seg, 'year'), 'ArrowRight');
    expect(seg.selectedKey).toBe('day'); // wraps
    press(item(seg, 'day'), 'ArrowLeft');
    expect(seg.selectedKey).toBe('year');
    press(item(seg, 'year'), 'Home');
    expect(seg.selectedKey).toBe('day');
    press(item(seg, 'day'), 'End');
    expect(seg.selectedKey).toBe('year');
    expect(outer).not.toHaveBeenCalled();
    document.removeEventListener('keydown', outer);
  });

  it('manual activation only moves focus; keyboard focus shows data-focus-visible', () => {
    const seg = mount({ activation: 'manual' });
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab' }));
    item(seg, 'day').focus();
    expect(item(seg, 'day').dataset.focusVisible).toBe('true');
    press(item(seg, 'day'), 'ArrowRight');
    expect(document.activeElement).toBe(item(seg, 'week'));
    expect(seg.selectedKey).toBe('day');
  });

  it('hover and press are mirrored as data attributes; destroy removes the listeners', () => {
    const onSelectionChange = vi.fn();
    const seg = mount({ onSelectionChange });
    item(seg, 'week').dispatchEvent(new PointerEvent('pointerenter', { pointerType: 'mouse' }));
    expect(item(seg, 'week').dataset.hovered).toBe('true');
    item(seg, 'week').dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    expect(item(seg, 'week').dataset.pressed).toBe('true');
    seg.destroy();
    item(seg, 'week').click();
    expect(onSelectionChange).not.toHaveBeenCalled();
  });

  it('tablist role: tabs with aria-selected, same keyboard, no second slider shown', () => {
    const seg = mount({ role: 'tablist', separators: true, items: ITEMS.map(i => ({ ...i, attrs: { 'aria-controls': `panel-${i.id}` } })) });
    expect(seg.el.getAttribute('role')).toBe('tablist');
    expect(item(seg, 'day').getAttribute('role')).toBe('tab');
    expect(item(seg, 'day').getAttribute('aria-selected')).toBe('true');
    expect(item(seg, 'day').hasAttribute('aria-checked')).toBe(false);
    expect(item(seg, 'week').getAttribute('aria-controls')).toBe('panel-week');
    item(seg, 'day').focus();
    press(item(seg, 'day'), 'ArrowRight');
    expect(item(seg, 'week').getAttribute('aria-selected')).toBe('true');
    expect(item(seg, 'day').getAttribute('aria-selected')).toBe('false');
    const slider = document.createElement('span'); slider.className = 'tab-slider';
    seg.el.prepend(slider); // what core/slider.js does to every tablist
    expect(getComputedStyle(slider).display).toBe('none');
    expect(getComputedStyle(item(seg, 'day').querySelector('.segment__separator')).display).toBe('none'); // still the first item
  });

  it('hydrates server-built markup', () => {
    const host = document.createElement('div');
    host.innerHTML = segmentHtml({ items: ITEMS, defaultSelectedKey: 'week' });
    document.body.append(host);
    const seg = hydrateSegment(host.firstElementChild);
    expect(seg.selectedKey).toBe('week');
    host.querySelector('[data-key="year"]').click();
    expect(seg.selectedKey).toBe('year');
  });
});
