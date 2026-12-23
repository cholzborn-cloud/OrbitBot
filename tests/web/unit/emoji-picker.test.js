import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import '../../../crates/server/assets/core/tokens.css';
import '../../../crates/server/assets/core/heroui.css';
import '../../../crates/server/assets/core/emoji-picker.css';
import {
  categoriesFromTuples, createEmojiPicker, EMOJI_CATEGORIES, EMOJI_SKIN_TONES, mountEmojiPicker, openEmojiPicker, withSkinTone,
} from '../../../crates/server/assets/core/emoji-picker.js';
import { closeAllPopovers } from '../../../crates/server/assets/core/popover.js';
import { t } from '../../../crates/server/assets/core/i18n.js';

beforeEach(() => { localStorage.removeItem('orbit.emoji.recent'); document.documentElement.dataset.motion = 'reduce'; });
afterEach(() => { closeAllPopovers(); document.body.innerHTML = ''; delete document.documentElement.dataset.motion; localStorage.removeItem('orbit.emoji.recent'); });

const frame = () => new Promise(resolve => requestAnimationFrame(() => resolve()));
const key = (target, name) => target.dispatchEvent(new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true }));
const type = (input, text) => { input.value = text; input.dispatchEvent(new Event('input', { bubbles: true })); };
const mount = (options = {}) => { const host = document.createElement('div'); document.body.append(host); return mountEmojiPicker(host, { autoFocus: false, ...options }); };
const items = picker => [...picker.el.querySelectorAll('.emoji-picker__item')];
const focusedIndex = picker => items(picker).findIndex(item => item.dataset.focused === 'true');

describe('emoji-picker data', () => {
  it('ships categories with a footer icon each and a skin tone list as HeroUI', () => {
    expect(EMOJI_CATEGORIES.map(category => category.id)).toEqual(['smileys', 'people', 'nature', 'food', 'activity', 'travel', 'objects', 'symbols', 'flags']);
    expect(EMOJI_CATEGORIES.every(category => category.icon && category.emojis.length >= 15)).toBe(true);
    expect(EMOJI_SKIN_TONES.map(tone => tone.id)).toEqual(['default', 'light', 'medium-light', 'medium', 'medium-dark', 'dark']);
  });

  it('withSkinTone puts the modifier after the first code point', () => {
    expect(withSkinTone('👍', 'medium')).toBe('👍🏽');
    expect(withSkinTone('✌️', 'dark')).toBe('✌🏿');
    expect(withSkinTone('👍', 'default')).toBe('👍');
  });

  it('categoriesFromTuples keeps the app tuples and their names', () => {
    const categories = categoriesFromTuples([['Smileys', '😀', 'grinsen'], ['Herzen', '❤️', 'herz']]);
    expect(categories.map(category => category.id)).toEqual(['Smileys', 'Herzen']);
    expect(categories[0].emojis[0]).toMatchObject({ emoji: '😀', name: 'grinsen' });
  });
});

describe('emoji-picker panel', () => {
  it('renders the HeroUI parts with the measured sizes', () => {
    const picker = mount();
    expect(picker.el.className).toContain('emoji-picker__popover--md');
    expect(picker.el.getBoundingClientRect().width).toBe(280);
    expect(picker.el.getBoundingClientRect().height).toBe(350);
    expect(picker.el.querySelector('.emoji-picker__content')).not.toBe(null);
    expect(picker.el.querySelector('.search-field__group').getBoundingClientRect().height).toBe(36);
    expect(picker.el.querySelector('.emoji-picker__skin-tone-picker').getBoundingClientRect().width).toBe(24);
    const grid = picker.el.querySelector('.emoji-picker__grid');
    expect(grid.getAttribute('role')).toBe('listbox');
    const [first] = items(picker);
    expect(first.getAttribute('role')).toBe('option');
    expect(first.getBoundingClientRect().width).toBe(36);
    expect(getComputedStyle(first).fontSize).toBe('24px');
    expect(picker.el.querySelector('.emoji-picker__footer').children.length).toBe(EMOJI_CATEGORIES.length);
  });

  it('sizes change popover and emoji size', () => {
    const small = mount({ size: 'sm' }), large = mount({ size: 'lg' });
    expect(small.el.getBoundingClientRect().width).toBe(240);
    expect(getComputedStyle(items(small)[0]).fontSize).toBe('20px');
    expect(large.el.getBoundingClientRect().height).toBe(420);
    expect(getComputedStyle(items(large)[0]).fontSize).toBe('28px');
  });

  it('search filters by name and emoji, the empty state shows when nothing matches', () => {
    const picker = mount();
    const input = picker.el.querySelector('input');
    type(input, 'pizza');
    expect(items(picker).map(item => item.textContent)).toEqual(['🍕']);
    expect(picker.el.querySelector('.search-field').dataset.empty).toBe('false');
    expect(picker.el.querySelector('.search-field__clear-button').hidden).toBe(false);
    type(input, 'zzzz-nothing');
    expect(items(picker)).toHaveLength(0);
    expect(picker.el.querySelector('.emoji-picker__empty').textContent).toBe(t('Keine Emojis gefunden', 'No emoji found'));
    picker.el.querySelector('.search-field__clear-button').click();
    expect(input.value).toBe('');
    expect(items(picker).length).toBeGreaterThan(300);
  });

  it('keyboard: arrows move a virtual focus in two dimensions, Enter picks', () => {
    const onSelect = vi.fn();
    const picker = mount({ onSelect });
    const input = picker.el.querySelector('input');
    input.focus();
    key(input, 'ArrowDown');
    expect(focusedIndex(picker)).toBe(0);
    expect(input.getAttribute('aria-activedescendant')).toBe(items(picker)[0].id);
    expect(items(picker)[0].dataset.focusVisible).toBe('true');
    key(input, 'ArrowRight');
    expect(focusedIndex(picker)).toBe(1);
    key(input, 'ArrowDown');
    expect(focusedIndex(picker)).toBe(7); // six columns in 280 px, as HeroUI
    key(input, 'ArrowLeft');
    expect(focusedIndex(picker)).toBe(6);
    key(input, 'ArrowUp');
    expect(focusedIndex(picker)).toBe(0);
    key(input, 'End');
    expect(focusedIndex(picker)).toBe(items(picker).length - 1);
    key(input, 'Home');
    key(input, 'Enter');
    expect(onSelect).toHaveBeenCalledWith('😀', expect.objectContaining({ emoji: '😀' }));
    expect(document.activeElement).toBe(input);
  });

  it('grid keys stay inside the picker (a host menu on document never sees them)', () => {
    const picker = mount();
    const input = picker.el.querySelector('input');
    const seen = vi.fn();
    document.addEventListener('keydown', seen);
    key(input, 'ArrowDown'); key(input, 'Home'); key(input, 'ArrowUp');
    key(input, 'Escape');
    document.removeEventListener('keydown', seen);
    expect(seen.mock.calls.map(([event]) => event.key)).toEqual(['Escape']);
  });

  it('click picks, marks the item selected and remembers it as recent', () => {
    const onSelect = vi.fn();
    const picker = mount({ onSelect });
    const heart = items(picker).find(item => item.dataset.key === '❤️');
    heart.click();
    expect(onSelect).toHaveBeenCalledWith('❤️', expect.anything());
    expect(heart.dataset.selected).toBe('true');
    expect(heart.getAttribute('aria-selected')).toBe('true');
    expect(JSON.parse(localStorage.getItem('orbit.emoji.recent'))).toEqual(['❤️']);
    const again = mount();
    expect(again.el.querySelector('.emoji-picker__footer').children.length).toBe(EMOJI_CATEGORIES.length + 1);
    expect(items(again)[0].dataset.key).toBe('❤️');
  });

  it('footer jumps to a category', () => {
    const picker = mount({ recent: false });
    const grid = picker.el.querySelector('.emoji-picker__grid');
    picker.el.querySelector('.emoji-picker__footer [data-category="food"]').click();
    expect(grid.scrollTop).toBeGreaterThan(0);
    expect(picker.el.querySelector('.emoji-picker__footer [data-category="food"]').dataset.selected).toBe('true');
    expect(items(picker)[focusedIndex(picker)].dataset.category).toBe('food');
  });

  it('skin tones: the option row opens next to the button and recolours tone emoji', async () => {
    const onSkinToneChange = vi.fn();
    const picker = mount({ onSkinToneChange });
    const button = picker.el.querySelector('.emoji-picker__skin-tone-picker');
    button.click();
    const row = document.querySelector('.popover .emoji-picker__skin-tone-options');
    expect(row.children).toHaveLength(6);
    expect(row.querySelector('[data-selected="true"]').dataset.id).toBe('default');
    row.querySelector('[data-id="dark"]').click();
    expect(onSkinToneChange).toHaveBeenCalledWith('dark');
    expect(button.textContent).toBe('✋🏿');
    expect(items(picker).some(item => item.dataset.key === '👍🏿')).toBe(true);
    expect(items(picker).some(item => item.dataset.key === '😀')).toBe(true);
    await frame();
  });

  it('custom categories and app tuples replace the built-in data', () => {
    const picker = mount({ categories: [{ id: 'work', label: 'Work', icon: '💼', emojis: ['💼', ['🐛', 'bug']] }], recent: false });
    expect(items(picker).map(item => item.textContent)).toEqual(['💼', '🐛']);
    const tuples = mount({ emojis: [['Smileys', '😀', 'grinsen']], recent: false });
    type(tuples.el.querySelector('input'), 'grins');
    expect(items(tuples).map(item => item.getAttribute('aria-label'))).toEqual(['grinsen']);
  });

  it('destroy removes the panel', () => {
    const picker = mount();
    picker.destroy();
    expect(picker.el.isConnected).toBe(false);
  });
});

describe('emoji-picker popover', () => {
  it('trigger opens the popover, a pick updates the value and closes it', async () => {
    const onChange = vi.fn();
    const picker = createEmojiPicker({ onChange });
    document.body.append(picker.el);
    expect(picker.el.className).toBe('emoji-picker__trigger');
    expect(picker.el.querySelector('.emoji-picker__value').textContent).toBe('😀');
    picker.el.click();
    const popover = document.querySelector('.popover.emoji-picker__popover');
    expect(popover).not.toBe(null);
    expect(picker.el.getAttribute('aria-expanded')).toBe('true');
    expect(popover.getBoundingClientRect().width).toBe(280);
    expect(getComputedStyle(popover).borderTopLeftRadius).toBe('16px');
    await frame();
    expect(document.activeElement).toBe(popover.querySelector('input'));
    popover.querySelector('.emoji-picker__item[data-key="🎉"]').click();
    expect(onChange).toHaveBeenCalledWith('🎉');
    expect(picker.getValue()).toBe('🎉');
    expect(picker.el.querySelector('.emoji-picker__value').textContent).toBe('🎉');
    expect(document.querySelector('.popover.emoji-picker__popover')).toBe(null);
    expect(picker.el.getAttribute('aria-expanded')).toBe('false');
  });

  it('Escape closes the popover and returns focus to the trigger', async () => {
    const picker = createEmojiPicker({});
    document.body.append(picker.el);
    picker.open();
    await frame();
    key(document.activeElement, 'Escape');
    expect(document.querySelector('.popover.emoji-picker__popover')).toBe(null);
    expect(document.activeElement).toBe(picker.el);
  });

  it('the skin tone popover stays nested: choosing a tone keeps the picker open', async () => {
    const anchor = document.createElement('button');
    document.body.append(anchor);
    const opened = openEmojiPicker(anchor, { onSelect: () => {} });
    opened.el.querySelector('.emoji-picker__skin-tone-picker').click();
    document.querySelector('.emoji-picker__skin-tone-option[data-id="light"]').click();
    expect(opened.el.isConnected).toBe(true);
    expect(document.querySelector('.emoji-picker__skin-tone-options')).toBe(null);
    opened.close(false);
    expect(opened.el.isConnected).toBe(false);
  });

  it('disabled trigger does not open', () => {
    const picker = createEmojiPicker({ isDisabled: true });
    document.body.append(picker.el);
    picker.el.click();
    expect(document.querySelector('.popover')).toBe(null);
    expect(Number(getComputedStyle(picker.el).opacity)).toBeLessThan(1);
  });
});

describe('emoji-picker HeroUI details', () => {
  it('announces a listbox popup on the trigger, none on the skin tone button', () => {
    const picker = createEmojiPicker();
    document.body.append(picker.el);
    expect(picker.el.getAttribute('aria-haspopup')).toBe('listbox');
    const inline = mount();
    expect(inline.el.querySelector('.emoji-picker__skin-tone-picker').hasAttribute('aria-haspopup')).toBe(false);
  });

  it('lays the grid out like GridLayout: 6 columns 6 px apart, centred, rows 2 px apart (md)', async () => {
    const picker = mount();
    await frame(); await frame();
    const grid = picker.el.querySelector('.emoji-picker__grid');
    const [a, b] = items(picker), box = grid.getBoundingClientRect();
    expect(Math.round(b.getBoundingClientRect().left - a.getBoundingClientRect().left)).toBe(42);
    expect(Math.round(a.getBoundingClientRect().left - box.left)).toBe(9);
    expect(getComputedStyle(grid).rowGap).toBe('2px');
    expect(getComputedStyle(a).lineHeight).toBe('36px');
  });

  it('accepts custom tones, a custom footer and names the skin tone options', async () => {
    const tones = [{ id: 'default', label: 'Default', modifier: '', emoji: '👍' }, { id: 'dark', label: 'Dark', modifier: '🏿', emoji: '👍🏿' }];
    const picker = mount({ tones, footer: '<span class="mine">Preview</span>' });
    const skin = picker.el.querySelector('.emoji-picker__skin-tone-picker');
    expect(skin.textContent).toBe('👍');
    expect(picker.el.querySelector('.emoji-picker__footer .mine')).toBeTruthy();
    expect(picker.el.querySelector('.emoji-picker__footer button')).toBe(null);
    skin.click();
    await frame();
    const row = document.querySelector('[data-slot="emoji-picker-skin-tone-options"]');
    expect([...row.children].map(button => button.dataset.id)).toEqual(['default', 'dark']);
  });
});
