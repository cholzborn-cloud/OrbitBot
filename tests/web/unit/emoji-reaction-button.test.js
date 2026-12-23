import { afterEach, describe, expect, it, vi } from 'vitest';
import '../../../crates/server/assets/core/tokens.css';
import '../../../crates/server/assets/core/emoji-reaction-button.css';
import { createEmojiReactionButton, emojiReactionButtonHtml, reactionLabel } from '../../../crates/server/assets/core/emoji-reaction-button.js';

afterEach(() => { document.body.innerHTML = ''; });

const mount = options => { const button = createEmojiReactionButton(options); document.body.append(button.el); return button; };

describe('emoji-reaction-button', () => {
  it('renders the HeroUI parts, size class and toggle semantics', () => {
    const { el } = mount({ emoji: '❤️', count: 12, defaultSelected: true, size: 'lg' });
    expect(el.tagName).toBe('BUTTON');
    expect(el.className).toBe('emoji-reaction-button emoji-reaction-button--lg');
    expect(el.getAttribute('aria-pressed')).toBe('true');
    expect(el.dataset.selected).toBe('true');
    expect(el.querySelector('.emoji-reaction-button__emoji').textContent).toBe('❤️');
    expect(el.querySelector('.emoji-reaction-button__count').textContent).toBe('12');
    expect(el.getAttribute('aria-label')).toBe(reactionLabel('❤️', 12, true));
  });

  it('measures like HeroUI md: 24 px high, 4/6 padding, 6 gap, full pill', () => {
    const { el } = mount({ emoji: '👍', count: 5 });
    const style = getComputedStyle(el);
    expect(el.getBoundingClientRect().height).toBe(24);
    expect(style.padding).toBe('4px 6px');
    expect(style.gap).toBe('6px');
    expect(parseFloat(style.borderTopLeftRadius)).toBeGreaterThan(1000);
  });

  it('uncontrolled: a click toggles and moves the count, onChange gets the next state', () => {
    const onChange = vi.fn();
    const button = mount({ emoji: '👍', count: 5, onChange });
    button.el.click();
    expect(onChange).toHaveBeenLastCalledWith(true);
    expect(button.isSelected()).toBe(true);
    expect(button.el.getAttribute('aria-pressed')).toBe('true');
    expect(button.el.querySelector('.emoji-reaction-button__count').textContent).toBe('6');
    button.el.click();
    expect(onChange).toHaveBeenLastCalledWith(false);
    expect(button.el.hasAttribute('data-selected')).toBe(false);
    expect(button.el.querySelector('.emoji-reaction-button__count').textContent).toBe('5');
  });

  it('controlled: a click only reports; setSelected / setCount render', () => {
    const onChange = vi.fn();
    const button = mount({ emoji: '👍', count: 1, selected: false, onChange });
    button.el.click();
    expect(onChange).toHaveBeenCalledWith(true);
    expect(button.isSelected()).toBe(false);
    button.setSelected(true); button.setCount(2);
    expect(button.el.dataset.selected).toBe('true');
    expect(button.el.querySelector('.emoji-reaction-button__count').textContent).toBe('2');
    button.setCount(null);
    expect(button.el.querySelector('.emoji-reaction-button__count')).toBe(null);
  });

  it('keyboard: Space and Enter toggle (native button), read-only blocks them', () => {
    const onChange = vi.fn();
    const button = mount({ emoji: '👍', count: 1, isReadOnly: true, onChange });
    expect(button.el.dataset.readonly).toBe('true');
    const enter = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true });
    button.el.dispatchEvent(enter);
    expect(enter.defaultPrevented).toBe(true);
    button.el.click();
    expect(onChange).not.toHaveBeenCalled();
    expect(getComputedStyle(button.el).pointerEvents).toBe('none');
  });

  it('disabled: native disabled + data-disabled, dimmed, no change', () => {
    const onChange = vi.fn();
    const button = mount({ emoji: '👍', count: 1, isDisabled: true, onChange });
    expect(button.el.disabled).toBe(true);
    expect(button.el.dataset.disabled).toBe('true');
    expect(Number(getComputedStyle(button.el).opacity)).toBeLessThan(1);
    button.el.click();
    expect(onChange).not.toHaveBeenCalled();
  });

  it('forced states: pressed scales down, selected count turns accent', () => {
    document.body.innerHTML = emojiReactionButtonHtml({ emoji: '👍', count: 5, selected: true, attrs: { 'data-pressed': 'true' } });
    const el = document.body.firstElementChild;
    expect(getComputedStyle(el).transform).toMatch(/matrix\(0\.95/);
    const accent = getComputedStyle(document.documentElement).getPropertyValue('--accent').trim();
    expect(accent).not.toBe('');
    expect(getComputedStyle(el.querySelector('.emoji-reaction-button__count')).color).not.toBe(getComputedStyle(el).color);
  });

  it('html variant escapes and passes extra attributes; count null leaves the count out', () => {
    const markup = emojiReactionButtonHtml({ emoji: '<x>', count: null, attrs: { 'data-reaction': '"👍"', hidden: false } });
    expect(markup).toContain('&lt;x&gt;');
    expect(markup).toContain('data-reaction="&quot;👍&quot;"');
    expect(markup).not.toMatch(/ hidden[ >=]/);
    expect(markup).not.toContain('emoji-reaction-button__count');
  });

  it('destroy removes the listeners', () => {
    const onChange = vi.fn();
    const button = mount({ emoji: '👍', count: 1, onChange });
    button.destroy();
    button.el.click();
    expect(onChange).not.toHaveBeenCalled();
  });
});
