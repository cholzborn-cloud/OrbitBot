// Nutzertest step 8 (W4): a mail address in a narrow routine card wraps after its "@", never at a random letter.
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import css from '../../../crates/server/assets/routines.css?raw';
import tokens from '../../../crates/server/assets/core/tokens.css?raw';
import { escAddress } from '../../../crates/server/assets/core/ui.js';

let style;
beforeAll(() => { style = document.createElement('style'); style.textContent = tokens + css; document.head.append(style); });
afterAll(() => { style.remove(); document.body.replaceChildren(); });

/** The words (runs without spaces inside one text node) whose first and last letter sit on different lines. */
function splitWords(element) {
  const split = [];
  const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    for (const match of node.textContent.matchAll(/\S+/g)) {
      const top = at => { const range = document.createRange(); range.setStart(node, at); range.setEnd(node, at + 1); return Math.round(range.getBoundingClientRect().top); };
      if (top(match.index) !== top(match.index + match[0].length - 1)) split.push(match[0]);
    }
  }
  return split;
}

describe('escAddress', () => {
  it('escapes like esc and lets an address wrap after its @', () => {
    expect(escAddress('Bei neuer Mail · <a>@b & c.beispiel@outlook.com')).toBe('Bei neuer Mail · <span class="address">&lt;a&gt;@<wbr>b</span> &amp; <span class="address">c.beispiel@<wbr>outlook.com</span>');
    expect(escAddress('@ allein, a@ und @b')).toBe('@ allein, a@ und @b');
  });

  it('keeps both halves of the address whole in an open card of the narrow panel', () => {
    for (let width = 236; width <= 320; width += 4) card(width, 'Bei neuer Mail · c.beispiel@outlook.com');
  });

  it('keeps an address with a hyphen whole when it fits on a line of its own', () => {
    let checked = 0;
    for (let width = 280; width <= 320; width += 4) { // the panel's card: about 120 to 160 px for the text
      const small = card(width, 'Bei neuer Mail · test-gmail@example.com');
      const address = small.querySelector('.address');
      const whole = Object.assign(document.createElement('span'), { textContent: address.textContent, style: 'position:absolute;white-space:nowrap' });
      small.append(whole);
      const fits = whole.getBoundingClientRect().width <= small.getBoundingClientRect().width;
      whole.remove();
      if (!fits) continue; // too long for one line: then it may only break after its @ (splitWords in card)
      expect(lines(address), `${width}px`).toBe(1);
      checked += 1;
    }
    expect(checked, 'widths where the address fits on one line').toBeGreaterThan(0);
  });

  it('keeps the closed row at two lines at most', () => {
    for (let width = 236; width <= 320; width += 4) {
      const small = card(width, 'Bei neuer Mail · c.beispiel@outlook.com · Gruppe Reiseplanung', false);
      const line = parseFloat(getComputedStyle(small).lineHeight);
      expect(small.getBoundingClientRect().height, `${width}px`).toBeLessThanOrEqual(2 * line + 1);
    }
  });
});

/** How many lines the contents of `element` take (a Range sees every line box, also inside an inline-block). */
function lines(element) {
  const range = document.createRange();
  range.selectNodeContents(element);
  return new Set([...range.getClientRects()].map(rect => Math.round(rect.top))).size;
}

/** A routine card (open by default) of `width` px with `text` as its schedule line; in an open card checks that no word is split. Returns the line. */
function card(width, text, open = true) {
      document.body.innerHTML = `<div style="width:${width}px"><div class="rt-row${open ? ' opened' : ''}"><div class="rt-row-header">
        <button type="button" class="rt-row-text"><b>Test-W4</b><small>${escAddress(text)}</small></button>
        <span class="rt-pause">An</span><span style="flex:none;width:40px"></span><button type="button" class="expander" style="width:32px"></button>
      </div></div></div>`;
  const small = document.querySelector('.rt-row-text small');
  if (open) expect(splitWords(small), `${width}px`).toEqual([]);
  return small;
}
