import { afterEach, describe, expect, it } from 'vitest';
import '../../../crates/server/assets/core/text-shimmer.css';
import { createTextShimmer, setText, textShimmerHtml } from '../../../crates/server/assets/core/text-shimmer.js';

afterEach(() => { document.body.innerHTML = ''; delete document.documentElement.dataset.motion; });

describe('text-shimmer', () => {
  it('renders the readable text and an inert, hidden copy with the HeroUI parts', () => {
    const el = createTextShimmer({ text: 'Thinking <now>' });
    document.body.append(el);
    expect(el.classList.contains('text-shimmer')).toBe(true);
    expect(el.dataset.slot).toBe('text-shimmer');
    const [text, copy] = el.children;
    expect(text.className).toBe('text-shimmer__text');
    expect(copy.className).toBe('text-shimmer__highlight');
    expect(text.textContent).toBe('Thinking <now>');
    expect(copy.textContent).toBe('Thinking <now>');
    expect(copy.getAttribute('aria-hidden')).toBe('true');
    expect(copy.hasAttribute('inert')).toBe(true);
  });

  it('escapes text and class in the HTML string', () => {
    const html = textShimmerHtml('<b>x</b>', { className: 'a"b' });
    expect(html).not.toContain('<b>');
    expect(html).toContain('&lt;b&gt;x&lt;/b&gt;');
    expect(html).toContain('a&quot;b');
  });

  it('stands out in light as much as in dark, and is solid with reduced motion in both', () => {
    const share = theme => { document.documentElement.dataset.theme = theme; const el = createTextShimmer({ text: 'A' }); el.style.color = 'rgb(0, 0, 0)'; document.body.append(el); return Number(/\/ ([\d.]+)\)/.exec(getComputedStyle(el.firstElementChild).color)?.[1] ?? 1); };
    try {
      expect(share('dark')).toBeCloseTo(.45); expect(share('light')).toBeCloseTo(.6);
      document.documentElement.dataset.motion = 'reduce';
      expect(share('light')).toBe(1);
    } finally { delete document.documentElement.dataset.theme; }
  });

  it('setText changes both layers and refuses other elements', () => {
    const el = createTextShimmer({ text: 'A' });
    expect(setText(el, 'Saving a file')).toBe(true);
    expect(el.children[0].textContent).toBe('Saving a file');
    expect(el.children[1].textContent).toBe('Saving a file');
    expect(setText(document.createElement('span'), 'x')).toBe(false);
    expect(setText(null, 'x')).toBe(false);
  });

  it('animates the highlight with translate and sets the spread variable', () => {
    const el = createTextShimmer({ text: 'Thinking', spread: '6ch' });
    document.body.append(el);
    const after = getComputedStyle(el.children[1], '::after');
    expect(after.animationName).toBe('text-shimmer');
    expect(after.animationIterationCount).toBe('infinite');
    expect(el.style.getPropertyValue('--spread').trim()).toBe('6ch');
  });

  it('reduced motion removes the highlight and makes the text solid', () => {
    const el = createTextShimmer({ text: 'Thinking' });
    el.style.color = 'rgb(255, 0, 0)';
    document.body.append(el);
    expect(getComputedStyle(el.children[1]).display).not.toBe('none');
    document.documentElement.dataset.motion = 'reduce';
    expect(getComputedStyle(el.children[1]).display).toBe('none');
    expect(getComputedStyle(el.children[0]).color).toBe('rgb(255, 0, 0)');
    delete document.documentElement.dataset.motion;
    el.dataset.reduceMotion = 'true';
    expect(getComputedStyle(el.children[1]).display).toBe('none');
  });
});
