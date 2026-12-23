import { afterEach, describe, expect, it, vi } from 'vitest';
import { checkboxButtonGroupHtml, circleCheck, createCheckboxButtonGroup, mountCheckboxButtonGroup } from '../../../crates/server/assets/core/checkbox-button-group.js';

const ITEMS = [
  { value: 'security', label: 'Security', description: 'Threat detection' },
  { value: 'storage', label: 'Storage', description: 'Backups' },
  { value: 'analytics', label: 'Analytics', description: 'Reports', disabled: true },
];
const cards = group => [...group.el.querySelectorAll('.checkbox-button-group__item')];
afterEach(() => { document.body.innerHTML = ''; });

describe('checkbox button group: render', () => {
  it('draws the HeroUI anatomy with label, description and one card per item', () => {
    const group = createCheckboxButtonGroup({ label: 'Select features', description: 'Choose all', items: ITEMS, defaultValue: ['security'] });
    document.body.append(group.el);
    expect(group.el.matches('.checkbox-group.checkbox-group--secondary.checkbox-button-group[role="group"][data-slot="checkbox-button-group"]')).toBe(true);
    const label = group.el.querySelector(':scope > .label');
    expect(label.textContent).toBe('Select features');
    expect(group.el.getAttribute('aria-labelledby')).toBe(label.id);
    expect(group.el.getAttribute('aria-describedby')).toBe(group.el.querySelector(':scope > .description').id);
    const [first, second, third] = cards(group);
    expect(first.tagName).toBe('BUTTON');
    expect(first.getAttribute('role')).toBe('checkbox');
    expect(first.getAttribute('aria-checked')).toBe('true');
    expect(first.dataset.selected).toBe('true');
    expect(second.getAttribute('aria-checked')).toBe('false');
    expect(second.hasAttribute('data-selected')).toBe(false);
    expect(third.disabled).toBe(true);
    expect(third.dataset.disabled).toBe('true');
    expect(first.querySelector('.checkbox__control.checkbox-button-group__indicator .checkbox__indicator svg')).not.toBeNull();
    expect(first.querySelector('.checkbox-button-group__item-content > .label').textContent).toBe('Security');
  });

  it('escapes text, keeps icon and content markup, passes data attributes through', () => {
    const html = checkboxButtonGroupHtml({ ariaLabel: 'x', items: [{ value: 'a"b', label: '<b>bold</b>', icon: 'check', content: '<i class="extra">1</i>', attrs: { 'data-multi': 2, onclick: 'x()' } }] });
    const host = document.createElement('div'); host.innerHTML = html;
    const card = host.querySelector('.checkbox-button-group__item');
    expect(card.querySelector('.label').innerHTML).toBe('&lt;b&gt;bold&lt;/b&gt;');
    expect(card.dataset.value).toBe('a"b');
    expect(card.dataset.multi).toBe('2');
    expect(card.querySelector('.checkbox-button-group__item-icon svg')).not.toBeNull();
    expect(card.querySelector('.extra')).not.toBeNull();
    expect(card.getAttribute('onclick')).toBe('x()'); // the name is valid; callers own their attrs
  });

  it('puts options.attrs on the root, but never over its own id, class or role', () => {
    const group = createCheckboxButtonGroup({ id: 'days', className: 'rt-days', ariaLabel: 'x', items: ITEMS, attrs: { 'data-part': 'weekly', id: 'other', class: 'x', role: 'list' } });
    expect(group.el.dataset.part).toBe('weekly');
    expect(group.el.id).toBe('days');
    expect(group.el.classList.contains('rt-days')).toBe(true);
    expect(group.el.getAttribute('role')).toBe('group');
  });

  it('indicator: custom icon gets data-custom, false draws none', () => {
    const custom = createCheckboxButtonGroup({ items: ITEMS, indicator: circleCheck() });
    expect(cards(custom)[0].querySelector('.checkbox-button-group__indicator[data-custom="true"] svg')).not.toBeNull();
    const none = createCheckboxButtonGroup({ items: ITEMS, indicator: false });
    expect(none.el.querySelector('.checkbox-button-group__indicator')).toBeNull();
  });

  it('grid layout, columns, variant, disabled and invalid set the documented classes and attributes', () => {
    const group = createCheckboxButtonGroup({ items: ITEMS, layout: 'grid', columns: 3, variant: 'primary', disabled: true, invalid: true, errorMessage: 'Pick one' });
    expect(group.el.classList.contains('checkbox-button-group--grid')).toBe(true);
    expect(group.el.classList.contains('checkbox-group--primary')).toBe(true);
    expect(group.el.dataset.columns).toBe('3');
    expect(group.el.getAttribute('aria-disabled')).toBe('true');
    expect(group.el.dataset.invalid).toBe('true');
    expect(cards(group).every(card => card.disabled && card.dataset.invalid === 'true')).toBe(true);
    expect(group.el.querySelector('.field-error').textContent).toBe('Pick one');
  });
});

describe('checkbox button group: behaviour', () => {
  it('a click toggles and reports all values; disabled cards do nothing', () => {
    const onChange = vi.fn();
    const group = createCheckboxButtonGroup({ items: ITEMS, defaultValue: ['security'], onChange });
    document.body.append(group.el);
    const [first, second, third] = cards(group);
    second.click();
    expect(onChange).toHaveBeenLastCalledWith(['security', 'storage'], expect.objectContaining({ value: 'storage', item: second }));
    first.click();
    expect(group.getValue()).toEqual(['storage']);
    expect(first.getAttribute('aria-checked')).toBe('false');
    third.click();
    expect(onChange).toHaveBeenCalledTimes(2);
  });

  it('every card is a tab stop and Space toggles it (native button)', () => {
    const group = createCheckboxButtonGroup({ items: ITEMS });
    document.body.append(group.el);
    expect(cards(group).slice(0, 2).every(card => card.tabIndex === 0)).toBe(true);
    cards(group)[1].focus();
    cards(group)[1].click(); // what Space / Enter do on a focused button
    expect(group.getValue()).toEqual(['storage']);
  });

  it('setValue changes the marks without onChange; setDisabled keeps an item disabled', () => {
    const onChange = vi.fn();
    const group = createCheckboxButtonGroup({ items: ITEMS, onChange });
    group.setValue(['storage', 'analytics']);
    expect(group.getValue()).toEqual(['storage', 'analytics']);
    expect(onChange).not.toHaveBeenCalled();
    group.setDisabled(true);
    expect(cards(group).every(card => card.disabled)).toBe(true);
    group.setDisabled(false);
    expect(cards(group).map(card => card.disabled)).toEqual([false, false, true]);
  });

  it('setItems replaces the cards and keeps the value', () => {
    const group = createCheckboxButtonGroup({ label: 'L', items: ITEMS, defaultValue: ['storage'] });
    group.setItems([{ value: 'storage', label: 'Storage' }, { value: 'new', label: 'New' }]);
    expect(cards(group).map(card => card.dataset.value)).toEqual(['storage', 'new']);
    expect(group.getValue()).toEqual(['storage']);
    expect(group.el.querySelectorAll(':scope > .label')).toHaveLength(1);
  });

  it('render(selected) draws the card again when it changes (render prop)', () => {
    const render = vi.fn(selected => `<span class="mark">${selected ? 'on' : 'off'}</span>`);
    const group = createCheckboxButtonGroup({ items: [{ value: 'a', ariaLabel: 'A', render }] });
    const card = cards(group)[0];
    expect(card.querySelector('.mark').textContent).toBe('off');
    card.click();
    expect(card.querySelector('.mark').textContent).toBe('on');
    expect(card.querySelector('.checkbox__control')).not.toBeNull();
  });

  it('mirrors hover and press as React Aria data attributes and stops after destroy', () => {
    const onChange = vi.fn();
    const group = createCheckboxButtonGroup({ items: ITEMS, onChange });
    document.body.append(group.el);
    const card = cards(group)[0];
    card.dispatchEvent(new PointerEvent('pointerenter', { pointerType: 'mouse' }));
    expect(card.dataset.hovered).toBe('true');
    card.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    expect(card.dataset.pressed).toBe('true');
    card.dispatchEvent(new PointerEvent('pointerleave'));
    expect(card.hasAttribute('data-hovered')).toBe(false);
    group.destroy();
    card.click();
    expect(onChange).not.toHaveBeenCalled();
  });

  it('mount adds the behaviour to markup from the HTML string (delegated app handlers see one click)', () => {
    const host = document.createElement('div');
    host.innerHTML = checkboxButtonGroupHtml({ ariaLabel: 'x', items: ITEMS });
    document.body.append(host);
    const clicks = vi.fn();
    host.addEventListener('click', event => { if (event.target.closest('[data-value="security"]')) clicks(); });
    const group = mountCheckboxButtonGroup(host.firstElementChild, {});
    host.querySelector('[data-value="security"]').click();
    expect(clicks).toHaveBeenCalledTimes(1);
    expect(group.getValue()).toEqual(['security']);
  });

  it('a ripple appears inside the card on press when ripple is on', () => {
    const group = createCheckboxButtonGroup({ items: ITEMS, ripple: true });
    document.body.append(group.el);
    const card = cards(group)[0];
    card.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, clientX: 10, clientY: 10, button: 0 }));
    expect(card.querySelector('.pressable-feedback__ripple .pressable-feedback__ripple-surface.--press')).not.toBeNull();
  });
});

describe('checkbox / radio button group stylesheets', () => {
  it('every rule parses, including the reduced-motion rules (no pseudo-element inside :is())', async () => {
    const files = [
      (await import('../../../crates/server/assets/core/checkbox-button-group.css?raw')).default,
      (await import('../../../crates/server/assets/core/radio-button-group.css?raw')).default,
    ];
    for (const text of files) {
      const sheet = new CSSStyleSheet();
      sheet.replaceSync(text);
      const flat = [...sheet.cssRules].flatMap(rule => rule instanceof CSSMediaRule ? [...rule.cssRules] : [rule]).filter(rule => rule.selectorText);
      const written = (text.replace(/\/\*[\s\S]*?\*\//g, '').replace(/@keyframes[^{]+\{(?:[^{}]*\{[^{}]*\})*[^{}]*\}/g, '').match(/[^{}]+\{[^{}]*\}/g) || []).length;
      expect(flat.length).toBe(written);
      expect(flat.some(rule => rule.selectorText.includes('html[data-motion="reduce"]'))).toBe(true);
    }
  });
});
