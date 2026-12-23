import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import {
  addHighlight, addHoldConfirm, addProgressFeedback, addRipple, bindPressableFeedback, createPressableFeedback,
  holdConfirmHtml, progressFeedbackHtml, resetPressableFeedback, rippleHtml,
} from '../../../crates/server/assets/core/pressable-feedback.js';
import css from '../../../crates/server/assets/core/pressable-feedback.css?raw';
import tokens from '../../../crates/server/assets/core/tokens.css?raw';

beforeAll(() => { const style = document.createElement('style'); style.textContent = tokens + css; document.head.append(style); });
afterEach(() => { document.body.innerHTML = ''; vi.useRealTimers(); delete document.documentElement.dataset.motion; });

const button = () => { const b = document.createElement('button'); b.type = 'button'; b.className = 'button'; b.textContent = 'Go'; b.style.cssText = 'position:relative;width:120px;height:36px'; document.body.append(b); return b; };
const down = (el, extra = {}) => el.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, pointerId: 1, pointerType: 'mouse', clientX: 10, clientY: 10, ...extra }));
const up = el => el.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, button: 0, pointerId: 1, pointerType: 'mouse' }));
const key = (el, type, k) => el.dispatchEvent(new KeyboardEvent(type, { key: k, bubbles: true }));

describe('markup', () => {
  it('rippleHtml carries the documented parts and options', () => {
    document.body.innerHTML = rippleHtml({ duration: 300, hoverOpacity: 0.1, minimumPressDuration: 100 });
    const ripple = document.querySelector('.pressable-feedback__ripple');
    expect(ripple.getAttribute('aria-hidden')).toBe('true');
    expect(ripple.dataset.duration).toBe('300');
    expect(ripple.style.getPropertyValue('--pressable-feedback-ripple-hover-opacity')).toBe('0.1');
    expect(ripple.querySelector('.pressable-feedback__ripple-surface')).not.toBeNull();
  });

  it('overlays default to sweep right, take duration as a CSS variable and escape class names', () => {
    document.body.innerHTML = holdConfirmHtml({ duration: 800, className: '"x' }) + progressFeedbackHtml({ sweep: 'up', autoReset: false, resetDelay: 50 });
    const hold = document.querySelector('.pressable-feedback__hold-confirm'), progress = document.querySelector('.pressable-feedback__progress-feedback');
    expect(hold.dataset.sweep).toBe('right');
    expect(hold.style.getPropertyValue('--pressable-feedback-hold-confirm-duration')).toBe('800ms');
    expect(hold.className).toContain('"x');
    expect(progress.dataset.sweep).toBe('up');
    expect(progress.dataset.autoReset).toBe('false');
    expect(progress.dataset.resetDelay).toBe('50');
    expect(getComputedStyle(hold).clipPath).toBe('inset(0px 100% 0px 0px)');
    expect(getComputedStyle(progress).clipPath).toBe('inset(100% 0px 0px)');
  });

  it('an unknown sweep falls back to right', () => {
    document.body.innerHTML = holdConfirmHtml({ sweep: 'diagonal' });
    expect(document.querySelector('[data-sweep]').dataset.sweep).toBe('right');
  });
});

describe('hold confirm', () => {
  it('reveals while held and confirms after the duration', () => {
    vi.useFakeTimers();
    const b = button(), onComplete = vi.fn();
    const { el } = addHoldConfirm(b, { duration: 500, onComplete });
    down(b);
    expect(el.dataset.holding).toBe('true');
    expect(getComputedStyle(el).clipPath).toBe('inset(0px)');
    vi.advanceTimersByTime(499);
    expect(onComplete).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(onComplete).toHaveBeenCalledTimes(1);
    expect(el.dataset.complete).toBe('true');
    up(b); // resetOnComplete: back to idle on release
    expect(el.dataset.holding).toBeUndefined();
    expect(el.dataset.complete).toBeUndefined();
  });

  it('releasing early cancels without confirming', () => {
    vi.useFakeTimers();
    const b = button(), onComplete = vi.fn();
    const { el } = addHoldConfirm(b, { duration: 500, onComplete });
    down(b); vi.advanceTimersByTime(300); up(b); vi.advanceTimersByTime(500);
    expect(onComplete).not.toHaveBeenCalled();
    expect(el.dataset.holding).toBeUndefined();
  });

  it('holds with Space / Enter from the keyboard', () => {
    vi.useFakeTimers();
    const b = button(), onComplete = vi.fn();
    addHoldConfirm(b, { duration: 200, onComplete });
    key(b, 'keydown', ' '); vi.advanceTimersByTime(200); key(b, 'keyup', ' ');
    key(b, 'keydown', 'Enter'); vi.advanceTimersByTime(100); key(b, 'keyup', 'Enter'); vi.advanceTimersByTime(200);
    expect(onComplete).toHaveBeenCalledTimes(1);
  });

  it('resetOnComplete: false keeps the overlay until reset', () => {
    vi.useFakeTimers();
    const b = button();
    const hold = addHoldConfirm(b, { duration: 100, resetOnComplete: false });
    down(b); vi.advanceTimersByTime(100); up(b);
    expect(hold.el.dataset.complete).toBe('true');
    hold.reset();
    expect(hold.el.dataset.complete).toBeUndefined();
  });

  it('does nothing on a disabled host, and the layer is hidden', () => {
    vi.useFakeTimers();
    const b = button(); b.disabled = true;
    const { el } = addHoldConfirm(b, { duration: 100 });
    down(b);
    expect(el.dataset.holding).toBeUndefined();
    expect(getComputedStyle(el).display).toBe('none');
  });
});

describe('progress feedback', () => {
  it('one click runs to completion, then resets after resetDelay', () => {
    vi.useFakeTimers();
    const b = button(), onComplete = vi.fn(), onReset = vi.fn();
    const { el } = addProgressFeedback(b, { duration: 400, resetDelay: 200, onComplete, onReset });
    b.click();
    expect(el.dataset.progressing).toBe('true');
    b.click(); // ignored while running
    vi.advanceTimersByTime(400);
    expect(onComplete).toHaveBeenCalledTimes(1);
    expect(el.dataset.complete).toBe('true');
    vi.advanceTimersByTime(200);
    expect(onReset).toHaveBeenCalledTimes(1);
    expect(el.dataset.progressing).toBeUndefined();
  });

  it('autoReset: false stays complete until resetPressableFeedback()', () => {
    vi.useFakeTimers();
    const b = button(), onReset = vi.fn();
    const { el } = addProgressFeedback(b, { duration: 100, autoReset: false, onReset });
    b.click(); vi.advanceTimersByTime(5000);
    expect(el.dataset.complete).toBe('true');
    resetPressableFeedback(b);
    expect(el.dataset.complete).toBeUndefined();
    expect(onReset).toHaveBeenCalledTimes(1);
  });
});

describe('ripple and highlight', () => {
  it('press grows the ripple, release fades it after the minimum press duration', () => {
    vi.useFakeTimers();
    const b = button();
    const { el } = addRipple(b, { minimumPressDuration: 100 });
    const surface = el.firstElementChild;
    down(b);
    expect(surface.classList.contains('--press')).toBe(true);
    expect(surface.getAnimations({ subtree: true }).length).toBeGreaterThan(0);
    up(b);
    expect(surface.classList.contains('--press')).toBe(true);
    vi.advanceTimersByTime(100);
    expect(surface.classList.contains('--press')).toBe(false);
  });

  it('hover adds the hover layer for mouse pointers only', () => {
    const b = button();
    const { el } = addRipple(b);
    b.dispatchEvent(new PointerEvent('pointerover', { bubbles: true, pointerType: 'touch' }));
    expect(el.firstElementChild.classList.contains('--hover')).toBe(false);
    b.dispatchEvent(new PointerEvent('pointerover', { bubbles: true, pointerType: 'mouse' }));
    expect(el.firstElementChild.classList.contains('--hover')).toBe(true);
    b.dispatchEvent(new PointerEvent('pointerout', { bubbles: true, pointerType: 'mouse', relatedTarget: document.body }));
    expect(el.firstElementChild.classList.contains('--hover')).toBe(false);
  });

  it('a keyboard press ripples from the centre', () => {
    const b = button();
    const { el } = addRipple(b);
    key(b, 'keydown', 'Enter');
    expect(el.firstElementChild.classList.contains('--press')).toBe(true);
  });

  it('addHighlight puts the shared overlay first', () => {
    const b = button();
    addHighlight(b);
    expect(b.firstElementChild.classList.contains('pressable-feedback__highlight')).toBe(true);
  });
});

describe('createPressableFeedback and the delegated binding', () => {
  it('builds a button with layers, fires onPress and mirrors states', () => {
    const onPress = vi.fn();
    const pf = createPressableFeedback({ className: 'button button--primary', label: '<b>Save</b>', highlight: true, ripple: true, onPress });
    document.body.append(pf.el);
    expect(pf.el.classList.contains('pressable-feedback')).toBe(true);
    expect(pf.el.textContent).toBe('<b>Save</b>'); // label is text, never markup
    expect(pf.el.querySelector('.pressable-feedback__highlight')).not.toBeNull();
    pf.el.click();
    expect(onPress).toHaveBeenCalledTimes(1);
    down(pf.el);
    expect(pf.el.dataset.pressed).toBe('true');
    pf.setDisabled(true);
    expect(pf.el.disabled).toBe(true);
    expect(pf.el.dataset.disabled).toBe('true');
    pf.destroy();
  });

  it('a div pressable is a keyboard button (Enter and Space press)', () => {
    const onPress = vi.fn();
    const pf = createPressableFeedback({ tag: 'div', label: 'Card', onPress });
    document.body.append(pf.el);
    expect(pf.el.getAttribute('role')).toBe('button');
    expect(pf.el.tabIndex).toBe(0);
    key(pf.el, 'keydown', 'Enter'); key(pf.el, 'keyup', ' ');
    expect(onPress).toHaveBeenCalledTimes(2);
  });

  it('bindPressableFeedback drives template markup and announces completion as DOM events', () => {
    vi.useFakeTimers();
    document.body.innerHTML = `<div id="root"><button type="button" class="button" id="b">Delete${holdConfirmHtml({ duration: 100 })}</button></div>`;
    const root = document.getElementById('root'), b = document.getElementById('b'), heard = vi.fn();
    root.addEventListener('holdconfirm', heard);
    const unbind = bindPressableFeedback(root);
    down(b.firstChild.parentElement); vi.advanceTimersByTime(100);
    expect(heard).toHaveBeenCalledTimes(1);
    up(b); unbind();
    down(b); vi.advanceTimersByTime(100);
    expect(heard).toHaveBeenCalledTimes(1); // unbound: no more listeners
  });
});
