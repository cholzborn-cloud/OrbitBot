import { afterEach, beforeAll, describe, expect, it } from 'vitest';
import { dropdown, dropdownHtml, selectField } from '../../../crates/server/assets/core/ui.js';
import { closeAllPopovers } from '../../../crates/server/assets/core/popover.js';

// The existing helper names now build HeroUI Cell Select: same value / change contract, one popover, full keyboard.
const style = document.createElement('style');
style.textContent = '.popover{position:fixed}.list-box-item{display:flex;height:24px}orbit-cell-select{display:block}.select__trigger{display:flex;width:200px;height:30px}';
document.head.append(style);
beforeAll(() => { document.documentElement.dataset.motion = 'reduce'; });
const press = (target, key, init = {}) => target.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init }));
const frames = () => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
const OPTIONS = [['a', 'Alpha'], ['b', 'Beta'], ['c', 'Gamma'], ['d', 'Delta']];
const make = (extra = {}) => { const element = dropdown({ id: 'dd', options: OPTIONS, value: 'b', label: 'Buchstabe', ...extra }); document.body.append(element); return element; };
const OPEN = '.cell-select__popover:not([data-exiting])';
const list = () => document.querySelector(OPEN);
const rows = () => [...document.querySelectorAll(`${OPEN} [role="option"]`)];
afterEach(() => { closeAllPopovers(); document.body.innerHTML = ''; });

describe('dropdown: the select contract', () => {
  it('reads its <option> children, shows the chosen label and has no native select', async () => {
    document.body.innerHTML = '<orbit-cell-select id="x" label="Wahl"><option value="1">Eins</option><option value="2" selected>Zwei</option></orbit-cell-select>';
    const element = document.querySelector('#x');
    expect(element.value).toBe('2');
    expect(element.querySelector('.cell-select__value').textContent).toBe('Zwei');
    expect(element.querySelector('select')).toBeNull();
    expect(element.trigger.getAttribute('aria-label')).toBe('Wahl');
    expect(element.trigger.getAttribute('aria-haspopup')).toBe('listbox');
    expect(element.trigger.getAttribute('aria-expanded')).toBe('false');
  });

  it('takes the first option when none is marked, and an unknown value shows nothing (like a select)', () => {
    const element = make({ value: 'zzz' });
    expect(element.value).toBe('a'); // dropdown() marks only a known value; the first one is the default
    element.value = 'nope';
    expect(element.value).toBe('');
    element.value = 'c';
    expect(element.value).toBe('c');
    expect(element.querySelector('.cell-select__value').textContent).toBe('Gamma');
  });

  it('works before it is in the page and escapes markup in labels', () => {
    const element = dropdown({ options: [['x', '<b>fett</b>']], value: 'x' });
    expect(element.value).toBe('x');
    document.body.append(element);
    expect(element.querySelector('.cell-select__value').textContent).toBe('<b>fett</b>');
    expect(dropdownHtml({ id: 'q"', options: [['v"', 'L']] })).not.toContain('q"');
  });

  it('setOptions swaps the choices and keeps a known value (else the first)', () => {
    const element = make();
    element.setOptions([['', 'Automatisch'], ['m1', 'Modell 1']], 'm1');
    expect(element.value).toBe('m1');
    element.setOptions([['', 'Automatisch']], 'gone');
    expect(element.value).toBe('');
    expect(element.querySelector('.cell-select__value').textContent).toBe('Automatisch');
  });

  it('disabled (property and attribute) disables the button and does not open', () => {
    const element = make();
    element.disabled = true;
    expect(element.trigger.disabled).toBe(true);
    element.trigger.click();
    expect(list()).toBeNull();
    element.disabled = false;
    expect(element.trigger.disabled).toBe(false);
  });

  it('selectField builds a labelled field around the same dropdown', () => {
    const chosen = [];
    const field = selectField({ label: 'Typ', options: ['eins', 'zwei'], value: 'zwei', onChange: value => chosen.push(value) });
    document.body.append(field);
    const element = field.querySelector('orbit-cell-select');
    expect(element.value).toBe('zwei');
    element.trigger.click();
    rows()[0].click();
    expect(chosen).toEqual(['eins']);
  });
});

describe('dropdown: the one menu look and behaviour', () => {
  it('opens the shared popover as a listbox with the chosen row marked, focus on it', () => {
    const element = make();
    element.trigger.click();
    const pop = list();
    expect(pop).not.toBeNull();
    expect(pop.querySelector('[role="listbox"]')).not.toBeNull();
    expect(rows().map(row => row.getAttribute('role'))).toEqual(['option', 'option', 'option', 'option']);
    expect(rows().map(row => row.getAttribute('aria-selected'))).toEqual(['false', 'true', 'false', 'false']);
    expect(document.activeElement).toBe(rows()[1]);
    expect(element.trigger.getAttribute('role')).toBeNull(); // the trigger stays a plain button (menu-button pattern)
    // At least as wide as the button and as a menu (the tokens are not loaded here: the menu width is set by hand).
    document.documentElement.style.setProperty('--menu-width', '240px');
    expect(parseFloat(getComputedStyle(pop).minWidth)).toBe(Math.max(element.trigger.offsetWidth, 240));
    document.documentElement.style.removeProperty('--menu-width');
  });

  it('choosing a row sets the value, fires ONE bubbling change, closes the list and returns focus to the button', async () => {
    const element = make();
    const seen = [];
    document.body.addEventListener('change', event => seen.push([event.target.id, event.target.value]));
    element.trigger.click();
    rows()[2].click();
    expect(element.value).toBe('c');
    expect(seen).toEqual([['dd', 'c']]);
    expect(list()).toBeNull();
    expect(document.activeElement).toBe(element.trigger);
    await frames();
    expect(element.trigger.getAttribute('aria-expanded')).toBe('false');
  });

  it('choosing the current value fires no change', () => {
    const element = make();
    let count = 0;
    element.onchange = () => { count++; };
    element.trigger.click();
    rows()[1].click();
    expect(count).toBe(0);
  });

  it('keyboard: ArrowDown on the button opens it; arrows, Home, End move; Enter picks; Escape closes and returns focus', async () => {
    const element = make();
    element.trigger.focus();
    press(element.trigger, 'ArrowDown');
    expect(list()).not.toBeNull();
    expect(document.activeElement).toBe(rows()[1]);
    press(document.activeElement, 'ArrowDown'); expect(document.activeElement).toBe(rows()[2]);
    press(document.activeElement, 'End'); expect(document.activeElement).toBe(rows()[3]);
    press(document.activeElement, 'ArrowDown'); expect(document.activeElement).toBe(rows()[0]);
    press(document.activeElement, 'Home'); expect(document.activeElement).toBe(rows()[0]);
    press(document.activeElement, 'Escape');
    expect(list()).toBeNull();
    expect(document.activeElement).toBe(element.trigger);
    expect(element.value).toBe('b');
    await frames();
    press(element.trigger, 'ArrowUp'); // with a chosen value ArrowUp opens on that row
    expect(document.activeElement).toBe(rows()[1]);
    press(document.activeElement, 'End');
    press(document.activeElement, 'Enter');
    expect(element.value).toBe('d');
  });

  it('type-ahead jumps to the next row that starts with the typed letters', () => {
    const element = make({ options: [['1', 'Apfel'], ['2', 'Birne'], ['3', 'Banane'], ['4', 'Bohne']] });
    element.trigger.click();
    press(document.activeElement, 'b');
    expect(document.activeElement.textContent).toBe('Birne');
    press(document.activeElement, 'b'); // a quick second letter narrows: "bb" matches nothing and stays
    expect(document.activeElement.textContent).toBe('Birne');
  });

  it('typing a letter on the closed select chooses the match without opening', () => {
    const element = make({ options: [['1', 'Apfel'], ['2', 'Birne']], value: '1' });
    element.trigger.focus();
    press(element.trigger, 'b');
    expect(list()).toBeNull();
    expect(element.value).toBe('2');
    expect(document.activeElement).toBe(element.trigger);
  });

  it('a second click on the button closes the list; only one list is open at a time', () => {
    const first = make();
    const second = dropdown({ id: 'dd2', options: OPTIONS, value: 'a' });
    document.body.append(second);
    first.trigger.click();
    second.trigger.click();
    expect(document.querySelectorAll(OPEN)).toHaveLength(1);
    second.trigger.click();
    expect(list()).toBeNull();
  });

  it('removing the dropdown removes its list from the page', () => {
    const element = make();
    element.trigger.click();
    element.remove();
    expect(document.querySelector('.cell-select__popover')).toBeNull();
  });

  it('inside another menu, choosing keeps that menu open (the dropdown hangs from it)', () => {
    const menu = document.createElement('div'); menu.className = 'pop open';
    document.body.append(menu);
    const element = dropdown({ options: OPTIONS, value: 'a' });
    menu.append(element);
    element.trigger.click();
    expect(menu.classList.contains('open')).toBe(true);
    expect(list()).not.toBeNull();
    rows()[3].click();
    expect(element.value).toBe('d');
    expect(menu.classList.contains('open')).toBe(true);
  });
});
