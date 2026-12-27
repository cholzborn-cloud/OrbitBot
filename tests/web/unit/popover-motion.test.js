import { afterEach, describe, expect, it } from 'vitest';
import '../../../crates/server/assets/core/tokens.css';
import '../../../crates/server/assets/core/heroui.css';
import { closeAllPopovers, foldPanel, openPopover } from '../../../crates/server/assets/core/popover.js';

const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
const press = () => document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })); // the pointer, not a key
const type = () => document.body.dispatchEvent(new KeyboardEvent('keydown', { key: '@', bubbles: true }));
afterEach(() => { closeAllPopovers(); press(); document.body.innerHTML = ''; });

describe('a list in the page folds like a popover', () => {
  const list = () => { const el = document.createElement('div'); el.className = 'popover-in-place'; el.textContent = 'x'; el.hidden = true; document.body.append(el); return el; };

  it('grows in and fades out, by key too, and typing on does not start it again', async () => {
    const el = list();
    press(); foldPanel(el, true);
    expect(el.getAnimations()).toHaveLength(1);
    foldPanel(el, false);
    expect([el.hidden, el.dataset.exiting]).toEqual([false, 'true']);
    await wait(300);
    expect(el.hidden).toBe(true);
    type(); foldPanel(el, true);
    expect(el.getAnimations()).toHaveLength(1);
    await wait(300);
    type(); foldPanel(el, true);
    expect(el.getAnimations().filter(animation => animation.playState === 'running')).toHaveLength(0);
  });

  it('shown again by key while it still fades, it stays', async () => {
    const el = list();
    press(); foldPanel(el, true); foldPanel(el, false);
    type(); foldPanel(el, true);
    await wait(400);
    expect(el.hidden).toBe(false);
  });
});

describe('a popover and the animations inside it', () => {
  it("a child's own animation neither ends its entrance nor takes it away", async () => {
    const child = document.createElement('i');
    press();
    const entry = openPopover(child, { x: 10, y: 10 });
    const end = () => child.dispatchEvent(new AnimationEvent('animationend', { bubbles: true }));
    end();
    expect(entry.el.dataset.entering).toBe('true');
    entry.close();
    end();
    expect(entry.el.isConnected).toBe(true);
    await wait(400);
    expect(entry.el.isConnected).toBe(false);
  });
});
