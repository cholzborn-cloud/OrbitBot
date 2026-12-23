import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { createInlineSelect, inlineSelectHtml } from '../../../crates/server/assets/core/inline-select.js';
import { closeAllPopovers, openPopover } from '../../../crates/server/assets/core/popover.js';

// HeroUI Pro Inline Select: ghost trigger, same select contract, multiple selection, custom indicator, nested popovers.
const press = (target, key) => target.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
const OPTIONS = [['email', 'Email'], ['push', 'Push Notification'], ['sms', 'SMS']];
const make = (extra = {}) => { const element = createInlineSelect({ label: 'Channel', options: OPTIONS, value: 'email', ...extra }); document.body.append(element); return element; };
const pops = () => [...document.querySelectorAll('.inline-select__popover:not([data-exiting])')];
const rows = () => [...pops()[0].querySelectorAll('[role="option"]')];

beforeAll(() => {
  document.documentElement.dataset.motion = 'reduce';
  const style = document.createElement('style');
  style.textContent = '.popover{position:fixed}.list-box-item{display:flex;height:24px}';
  document.head.append(style);
});
afterEach(() => { closeAllPopovers(); document.body.innerHTML = ''; });

describe('inline select', () => {
  it('renders the HeroUI parts and the ghost trigger', () => {
    const element = make();
    expect(element.tagName).toBe('ORBIT-INLINE-SELECT');
    expect(element.classList.contains('inline-select')).toBe(true);
    expect(element.trigger.className).toBe('select__trigger inline-select__trigger');
    expect(element.trigger.dataset.slot).toBe('inline-select-trigger');
    expect(element.querySelector('.inline-select__value').textContent).toBe('Email');
    expect(element.querySelector('svg.inline-select__indicator')).not.toBeNull();
    expect(element.querySelector('.cell-select__label')).toBeNull();
  });

  it('works from markup like dropdownHtml()', () => {
    document.body.innerHTML = `<p>Reply in ${inlineSelectHtml({ id: 'lang', label: 'Language', options: [['en', 'English'], ['de', 'Deutsch']], value: 'de' })}</p>`;
    const element = document.querySelector('#lang');
    expect(element.value).toBe('de');
    expect(element.trigger.getAttribute('aria-label')).toBe('Language');
  });

  it('opens at "bottom end" by default and honours placement', () => {
    const element = make();
    element.open();
    expect(pops()[0].dataset.placement).toBe('bottom');
    expect(pops()[0].classList.contains('select__popover')).toBe(true);
    element.close();
    element.style.cssText = 'display:inline-flex;margin-top:300px'; // room above, else the popover flips to the bottom
    element.setAttribute('placement', 'top start');
    element.open();
    expect(pops()[0].dataset.placement).toBe('top');
  });

  it('multiple selection toggles rows, stays open and lists the labels', () => {
    const onChange = vi.fn();
    const element = make({ multiple: true, value: ['email'], onChange });
    expect(element.value).toEqual(['email']);
    element.open();
    expect(pops()[0].querySelector('[role="listbox"]').getAttribute('aria-multiselectable')).toBe('true');
    rows()[1].click();
    expect(element.value).toEqual(['email', 'push']);
    expect(onChange).toHaveBeenLastCalledWith(['email', 'push'], element);
    expect(pops()).toHaveLength(1);
    expect(rows()[1].getAttribute('aria-selected')).toBe('true');
    expect(element.querySelector('.inline-select__value').textContent).toMatch(/^Email (and|und) Push Notification$/);
    rows()[0].click();
    expect(element.value).toEqual(['push']);
    expect(rows()[0].dataset.selected).toBeUndefined();
  });

  it('takes a custom indicator and custom rows', () => {
    const element = make({ indicator: '<svg data-custom="1" viewBox="0 0 24 24"></svg>', renderItem: option => `<span data-slot="label">#${option.label}</span>` });
    const indicator = element.querySelector('.inline-select__indicator');
    expect(indicator.dataset.custom).toBe('1');
    element.open();
    expect(rows()[0].textContent).toBe('#Email');
  });

  it('opening inside another popover keeps that popover open', () => {
    const outer = openPopover('<div class="holder"></div>', { x: 10, y: 10 });
    const element = createInlineSelect({ label: 'Category', options: OPTIONS, value: 'email' });
    outer.el.querySelector('.holder').append(element);
    element.open();
    expect(outer.el.isConnected).toBe(true);
    expect(pops()).toHaveLength(1);
    press(document.activeElement, 'Escape');
    expect(pops()).toHaveLength(0);
    expect(outer.el.isConnected).toBe(true);
  });

  it('does not open without options and shows its placeholder', () => {
    const element = make({ options: [], placeholder: 'Nothing' });
    element.trigger.click();
    expect(pops()).toHaveLength(0);
    expect(element.querySelector('.inline-select__value').textContent).toBe('Nothing');
  });
});
