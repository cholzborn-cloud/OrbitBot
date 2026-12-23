import { afterEach, describe, expect, it, vi } from 'vitest';
import { createRadioButtonGroup, mountRadioButtonGroup, radioButtonGroupHtml } from '../../../crates/server/assets/core/radio-button-group.js';

const ITEMS = [
  { value: 'starter', label: 'Starter' },
  { value: 'pro', label: 'Pro' },
  { value: 'team', label: 'Team', disabled: true },
  { value: 'enterprise', label: 'Enterprise' },
];
const cards = group => [...group.el.querySelectorAll('.radio-button-group__item')];
const key = (target, name) => target.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true }));
afterEach(() => { document.body.innerHTML = ''; });

describe('radio button group', () => {
  it('draws a radiogroup of radio cards with the HeroUI radio dot', () => {
    const group = createRadioButtonGroup({ label: 'Select a plan', items: ITEMS, defaultValue: 'pro' });
    expect(group.el.matches('.radio-group.radio-group--secondary.radio-button-group[role="radiogroup"][data-orientation="vertical"]')).toBe(true);
    const [first, second] = cards(group);
    expect(first.getAttribute('role')).toBe('radio');
    expect(second.getAttribute('aria-checked')).toBe('true');
    expect(second.querySelector('.radio__control.radio-button-group__indicator .radio__indicator')).not.toBeNull();
    expect(group.getValue()).toBe('pro');
  });

  it('roving tab stop: only the chosen card is tabbable, else the first enabled one', () => {
    const chosen = createRadioButtonGroup({ items: ITEMS, defaultValue: 'enterprise' });
    expect(cards(chosen).map(card => card.tabIndex)).toEqual([-1, -1, -1, 0]);
    const none = createRadioButtonGroup({ items: ITEMS });
    expect(cards(none).map(card => card.tabIndex)).toEqual([0, -1, -1, -1]);
  });

  it('a click chooses one card and reports its value; choosing it again does nothing', () => {
    const onChange = vi.fn();
    const group = createRadioButtonGroup({ items: ITEMS, defaultValue: 'pro', onChange });
    document.body.append(group.el);
    cards(group)[0].click();
    expect(onChange).toHaveBeenCalledWith('starter', expect.objectContaining({ value: 'starter' }));
    expect(cards(group)[1].getAttribute('aria-checked')).toBe('false');
    expect(cards(group)[0].tabIndex).toBe(0);
    cards(group)[0].click();
    expect(onChange).toHaveBeenCalledTimes(1);
  });

  it('arrow keys move focus and choose, skip disabled cards and wrap around', () => {
    const onChange = vi.fn();
    const group = createRadioButtonGroup({ items: ITEMS, defaultValue: 'pro', onChange });
    document.body.append(group.el);
    cards(group)[1].focus();
    key(cards(group)[1], 'ArrowDown');
    expect(document.activeElement).toBe(cards(group)[3]); // "team" is disabled
    expect(group.getValue()).toBe('enterprise');
    key(cards(group)[3], 'ArrowRight');
    expect(group.getValue()).toBe('starter');
    key(cards(group)[0], 'ArrowUp');
    expect(group.getValue()).toBe('enterprise');
    key(cards(group)[3], 'ArrowLeft');
    expect(group.getValue()).toBe('pro');
    expect(onChange).toHaveBeenCalledTimes(4);
    expect(cards(group).map(card => card.tabIndex)).toEqual([-1, 0, -1, -1]);
  });

  it('Home and End jump to the first and last enabled card; the key does not reach the document handler', () => {
    const group = createRadioButtonGroup({ items: ITEMS, defaultValue: 'pro' });
    document.body.append(group.el);
    const seen = vi.fn();
    document.addEventListener('keydown', seen);
    key(cards(group)[1], 'End');
    expect(group.getValue()).toBe('enterprise');
    key(cards(group)[3], 'Home');
    expect(group.getValue()).toBe('starter');
    expect(seen).not.toHaveBeenCalled();
    document.removeEventListener('keydown', seen);
  });

  it('a disabled group ignores clicks and keys', () => {
    const onChange = vi.fn();
    const group = createRadioButtonGroup({ items: ITEMS, defaultValue: 'pro', disabled: true, onChange });
    document.body.append(group.el);
    cards(group)[0].click();
    key(cards(group)[1], 'ArrowDown');
    expect(onChange).not.toHaveBeenCalled();
    expect(group.getValue()).toBe('pro');
  });

  it('setValue moves the mark and the tab stop without onChange', () => {
    const onChange = vi.fn();
    const group = createRadioButtonGroup({ items: ITEMS, defaultValue: 'pro', onChange });
    group.setValue('starter');
    expect(group.getValue()).toBe('starter');
    expect(cards(group)[0].tabIndex).toBe(0);
    group.setValue(null);
    expect(group.getValue()).toBe(null);
    expect(onChange).not.toHaveBeenCalled();
  });

  it('swatch cells: ariaLabel, title and data attributes for the Orbi shape / colour pickers', () => {
    const host = document.createElement('div');
    host.innerHTML = radioButtonGroupHtml({ ariaLabel: 'Colour', indicator: false, items: [{ value: '#fff', ariaLabel: 'White', title: 'White', attrs: { 'data-color': '#fff' }, render: () => '<i class="swatch"></i>' }] });
    const card = host.querySelector('[data-color="#fff"]');
    expect(card.getAttribute('aria-label')).toBe('White');
    expect(card.getAttribute('title')).toBe('White');
    expect(card.querySelector('.swatch')).not.toBeNull();
    const group = mountRadioButtonGroup(host.firstElementChild, {});
    card.click();
    expect(group.getValue()).toBe('#fff');
  });
});
