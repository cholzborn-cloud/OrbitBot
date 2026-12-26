// Shared helpers for the end-to-end checks.
import { expect } from '@playwright/test';

/** Picks an option of the shared HeroUI Cell Select like a person: open, click the row. */
export async function chooseOption(page, selector, value) {
  // A screen that refreshes in the background replaces the dropdown (and closes its list) under the click: then start again.
  await expect(async () => {
    await page.locator(`${selector} .select__trigger`).click({ timeout: 5000 });
    await page.locator(`.cell-select__popover:not([data-exiting]) [role="option"][data-value="${value}"]`).click({ timeout: 5000 });
  }).toPass({ timeout: 20000 });
}

/** The labels of a dropdown's choices, in order. */
export const optionLabels = (page, selector) => page.locator(selector).evaluate(element => element.options.map(option => option.label));

/**
 * Clicks `click` and records how `watch` moves for `ms` milliseconds: its computed transform (the element or its ::after,
 * looked up again each time because a rebuild replaces it) and how many animations run on it. Every animation found is also
 * read at a quarter, half and three quarters of its way. So one look at it is enough, and a slow machine that paints two frames
 * a second gives the same answer as a fast one: many transforms for a glide, two and no animation for a jump.
 */
export function sampleMotion(page, { click, watch, pseudo = '', slider = false, ms = 600 }) {
  return page.evaluate(({ click, watch, pseudo, slider, ms }) => new Promise(resolve => {
    const samples = [];
    const start = performance.now();
    const read = () => {
      const element = document.querySelector(watch);
      if (!element) return;
      const target = slider ? element.querySelector('.segment__indicator, :scope > .tab-slider') : element;
      if (!target) return;
      const note = count => {
        const style = getComputedStyle(target, pseudo || null);
        const transform = [style.transform, style.translate, style.insetInlineStart].filter(value => value && value !== 'none' && value !== 'auto').join(' ') || 'none';
        samples.push({ at: Math.round(performance.now() - start), transform, animations: count });
      };
      const running = target.getAnimations({ subtree: true });
      note(running.length);
      for (const animation of running) {
        const { delay, duration } = animation.effect.getComputedTiming();
        const now = animation.currentTime;
        for (const part of [.25, .5, .75]) { animation.currentTime = delay + duration * part; note(running.length); }
        animation.currentTime = now;
      }
    };
    // A script-driven glide is read the moment it starts, not a frame later.
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (...args) { const animation = animate.apply(this, args); read(); return animation; };
    read();
    document.querySelector(click).click();
    read(); // a CSS transition exists as soon as the style is read
    const loop = () => {
      read();
      if (performance.now() - start < ms) { requestAnimationFrame(loop); return; }
      Element.prototype.animate = animate;
      resolve(samples);
    };
    requestAnimationFrame(loop);
  }), { click, watch, pseudo, slider, ms });
}

export const glided = samples => ({
  distinct: new Set(samples.map(sample => sample.transform)).size,
  animated: samples.some(sample => sample.animations > 0),
});

/** Opens the details panel like a person: a click on the header pill (the same for an Orbi and a group). */
export async function openPanel(page) {
  await motionDone(page); // let a layout glide (sidebar, panel) end first
  await page.locator('#pill').click();
}

/** Opens "Alle Routinen", where routines are seen and changed (the event the search sends). */
export async function openRoutines(page) {
  await expect(async () => { // the event is heard only once the app has started
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:all-routines')));
    await expect(page.locator('#rtAll')).toBeVisible({ timeout: 1000 });
  }).toPass({ timeout: 15000 });
}

/** Waits until no finite animation or transition is running any more (endless ones, like a spinner, do not count). */
export async function motionDone(page) {
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))); // a move started by the last click has begun
  await expect.poll(() => page.evaluate(() => document.getAnimations().filter(animation => animation.effect?.getComputedTiming().iterations !== Infinity && animation.playState === 'running').length), { message: 'animations still running' }).toBe(0);
}

/** A real paste of `text` into the focused field, through the clipboard and Cmd/Ctrl+V, in Chromium and in WebKit. keyboard.insertText
 *  is no paste in WebKit: it cuts the text at maxlength before any event, as an input method does. The text is copied from the field
 *  itself (its value set by script, which maxlength does not cut), so the focus never leaves it; its value and caret come back first. */
export async function pasteText(page, text) {
  const before = await page.evaluate(text => {
    const field = document.activeElement, keep = [field.value, field.selectionStart, field.selectionEnd];
    field.value = text;
    field.select();
    return keep;
  }, text);
  await page.keyboard.press('ControlOrMeta+C');
  await page.evaluate(([value, start, end]) => {
    const field = document.activeElement;
    field.value = value;
    if (start != null) field.setSelectionRange(start, end);
  }, before);
  await page.keyboard.press('ControlOrMeta+V');
}
