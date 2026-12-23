import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { commandListHtml, createCommand, termsFilter } from '../../../crates/server/assets/core/command.js';

const key = (target, k, init = {}) => target.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...init }));
const type = (input, value) => { input.value = value; input.dispatchEvent(new Event('input', { bubbles: true })); };
const GROUPS = [
  { heading: 'Suggestions', items: [{ id: 'calendar', label: 'Calendar', icon: 'calendar' }, { id: 'calc', label: 'Calculator', disabled: true }, { id: 'emoji', label: 'Search emoji', keywords: ['smiley'] }] },
  { type: 'separator' },
  { heading: 'Settings', items: [{ id: 'profile', label: 'Profile', shortcut: '⌘P' }, { id: 'settings', label: 'Settings', shortcut: '⌘S' }] },
];
const labels = cmd => [...cmd.list.querySelectorAll('.command__item [data-slot="label"]')].map(n => n.textContent);
beforeAll(() => { document.documentElement.dataset.motion = 'reduce'; });
afterEach(() => { document.body.innerHTML = ''; });

describe('command markup', () => {
  it('renders groups, headings, separators, shortcuts and the empty state', () => {
    const box = document.createElement('div');
    box.innerHTML = commandListHtml(GROUPS);
    expect(box.querySelectorAll('.command__group[role="group"]')).toHaveLength(2);
    expect(box.querySelector('.command__group-heading').textContent).toBe('Suggestions');
    expect(box.querySelectorAll('.command__separator')).toHaveLength(1);
    expect(box.querySelector('[data-key="profile"] kbd').textContent).toBe('⌘P');
    expect(box.querySelector('[data-key="calc"]').dataset.disabled).toBe('true');
    box.innerHTML = commandListHtml(GROUPS, { query: 'nothing' });
    expect(box.querySelector('.command__empty')).not.toBeNull();
  });
  it('matches all terms with termsFilter', () => {
    expect(termsFilter('Switch to dark theme', 'dark theme')).toBe(true);
    expect(termsFilter('Switch to dark theme', 'dark light')).toBe(false);
  });
});

describe('command palette', () => {
  it('filters as you type (label and keywords), hides separators, focuses the first match', () => {
    const cmd = createCommand({ inline: true, groups: GROUPS });
    document.body.append(cmd.el);
    expect(cmd.el.querySelector('.command__input-group').dataset.empty).toBe('true');
    type(cmd.input, 'smil');
    expect(labels(cmd)).toEqual(['Search emoji']);
    expect(cmd.list.querySelector('.command__separator')).toBeNull();
    expect(cmd.list.querySelector('[data-focused="true"]').dataset.key).toBe('emoji');
    expect(cmd.input.getAttribute('aria-activedescendant')).toBe(cmd.list.querySelector('[data-key="emoji"]').id);
    expect(cmd.el.querySelector('.command__input-group').dataset.empty).toBe('false');
    type(cmd.input, 'zzz');
    expect(cmd.list.querySelector('.command__empty')).not.toBeNull();
  });

  it('arrows skip disabled commands and Enter runs the focused one', () => {
    const onAction = vi.fn();
    const cmd = createCommand({ inline: true, groups: GROUPS, onAction });
    document.body.append(cmd.el);
    key(cmd.input, 'ArrowDown');
    expect(cmd.list.querySelector('[data-focused]').dataset.key).toBe('calendar');
    key(cmd.input, 'ArrowDown');
    expect(cmd.list.querySelector('[data-focused]').dataset.key).toBe('emoji');
    expect(cmd.list.querySelector('[data-focused]').dataset.focusVisible).toBe('true');
    key(cmd.input, 'Enter');
    expect(onAction).toHaveBeenCalledWith('emoji', expect.objectContaining({ id: 'emoji' }), expect.anything());
    cmd.list.querySelector('[data-key="calc"]').click();
    expect(onAction).toHaveBeenCalledTimes(1);
  });

  it('opens over a backdrop, Escape clears the query then closes, focus returns', () => {
    const onOpenChange = vi.fn(), onInputChange = vi.fn();
    const opener = document.createElement('button'); document.body.append(opener); opener.focus();
    const cmd = createCommand({ groups: GROUPS, onOpenChange, onInputChange, backdrop: 'blur', size: 'lg' });
    cmd.open();
    expect(document.querySelector('.command__backdrop--blur .command__container .command__dialog--lg')).not.toBeNull();
    expect(document.activeElement).toBe(cmd.input);
    expect(onOpenChange).toHaveBeenLastCalledWith(true);
    type(cmd.input, 'cal');
    expect(onInputChange).toHaveBeenLastCalledWith('cal');
    key(cmd.input, 'Escape');
    expect(cmd.input.value).toBe('');
    expect(cmd.isOpen()).toBe(true);
    key(cmd.input, 'Escape');
    expect(cmd.isOpen()).toBe(false);
    expect(document.querySelector('.command__backdrop')).toBeNull();
    expect(document.activeElement).toBe(opener);
    expect(onOpenChange).toHaveBeenLastCalledWith(false);
  });

  it('closes on a backdrop press and after an action', () => {
    const cmd = createCommand({ groups: GROUPS });
    cmd.open();
    cmd.el.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    expect(cmd.isOpen()).toBe(false);
    cmd.open();
    cmd.list.querySelector('[data-key="profile"]').click();
    expect(cmd.isOpen()).toBe(false);
  });

  it('toggles with the hotkey and stops listening after destroy', () => {
    const cmd = createCommand({ groups: GROUPS, hotkey: 'mod+k' });
    key(window, 'k', { metaKey: true });
    expect(cmd.isOpen()).toBe(true);
    key(window, 'k', { ctrlKey: true });
    expect(cmd.isOpen()).toBe(false);
    cmd.destroy();
    key(window, 'k', { metaKey: true });
    expect(cmd.isOpen()).toBe(false);
  });

  it('leaves filtering to the caller with filter: false and setGroups', () => {
    const cmd = createCommand({ inline: true, filter: false, groups: GROUPS, onInputChange: query => cmd.setGroups([{ heading: 'Messages', items: [{ id: 'm1', label: `Hit for ${query}` }] }]) });
    document.body.append(cmd.el);
    type(cmd.input, 'hello');
    expect(labels(cmd)).toEqual(['Hit for hello']);
  });

  it('clear button empties the field', () => {
    const cmd = createCommand({ inline: true, groups: GROUPS });
    document.body.append(cmd.el);
    type(cmd.input, 'pro');
    cmd.el.querySelector('.command__input-group-clear-button').click();
    expect(cmd.input.value).toBe('');
    expect(labels(cmd)).toHaveLength(5);
  });
});

describe('command HeroUI details', () => {
  it('keeps Escape working after a click on a non-focusable part, and fits the visual viewport', () => {
    const cmd = createCommand({ groups: GROUPS, header: '<span class="head">Header</span>' });
    cmd.open();
    expect(cmd.dialog.tabIndex).toBe(-1);
    expect(cmd.el.style.getPropertyValue('--visual-viewport-height')).toMatch(/px$/);
    cmd.dialog.focus(); // what a click on the header does
    key(cmd.dialog, 'Escape');
    expect(cmd.isOpen()).toBe(false);
    cmd.destroy();
  });

  it('starts with defaultInputValue once, then opens empty', () => {
    const cmd = createCommand({ groups: GROUPS, defaultInputValue: 'prof' });
    cmd.open();
    expect(cmd.input.value).toBe('prof');
    expect(labels(cmd)).toEqual(['Profile']);
    cmd.close();
    cmd.open();
    expect(cmd.input.value).toBe('');
    cmd.destroy();
  });
});
