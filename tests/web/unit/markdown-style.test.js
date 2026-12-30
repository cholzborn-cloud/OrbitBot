import { afterAll, afterEach, beforeAll, describe, expect, it } from 'vitest';
import tokens from '../../../crates/server/assets/core/tokens.css?raw';
import blocks from '../../../crates/server/assets/core/blocks.css?raw';
import shimmer from '../../../crates/server/assets/core/text-shimmer.css?raw';
import { textShimmerHtml } from '../../../crates/server/assets/core/text-shimmer.js';
import { escName } from '../../../crates/server/assets/core/ui.js';
import heroui from '../../../crates/server/assets/core/heroui.css?raw';
import codeBlock from '../../../crates/server/assets/core/code-block.css?raw';
import markdown from '../../../crates/server/assets/core/markdown.css?raw';
import chat from '../../../crates/server/assets/chat.css?raw';
import { markdownHtml } from '../../../crates/server/assets/core/markdown.js';

// How the text building blocks of an answer look (the maintainer's choice): the computed styles, so a rule that is lost
// or too narrow shows up here.
let style;
beforeAll(() => { style = document.createElement('style'); style.textContent = [tokens, heroui, codeBlock, markdown, blocks, shimmer, chat].join('\n'); document.head.append(style); });
afterAll(() => style.remove());
afterEach(() => { document.body.innerHTML = ''; });
const mount = html => { document.body.innerHTML = html; return document.body.firstElementChild; };
const css = (el, pseudo) => getComputedStyle(el, pseudo);
// A colour as the browser computes it, for comparing with a custom property.
const resolved = (value, prop = 'color') => { const probe = document.createElement('span'); probe.style[prop] = value; document.body.append(probe); const c = css(probe)[prop]; probe.remove(); return c; };

describe('italic', () => {
  it('slants wherever italic is asked for: the UI font has no italic face, so the app keeps style synthesis on (weight stays off)', () => {
    const el = mount(`<div>${markdownHtml('Ein *kursiv* Wort.')}<span id="any">x</span></div>`);
    const em = el.querySelector('em');
    expect(css(em).fontStyle).toBe('italic');
    expect(css(em).fontSynthesisStyle).toBe('auto');
    // not only in an answer: any italic text in the app
    expect(css(el.querySelector('#any')).fontSynthesisStyle).toBe('auto');
    expect(css(el.querySelector('#any')).fontSynthesisWeight).toBe('none');
  });

  it('a quote stands upright, also outside a chat bubble; an <i> box (badges, dots) never slants', () => {
    const el = mount(`<div>${markdownHtml('> Ein Zitat')}<i id="badge">AB</i></div>`);
    expect(css(el.querySelector('blockquote')).fontStyle).toBe('normal');
    expect(css(el.querySelector('#badge')).fontStyle).toBe('normal');
  });
});

describe('links', () => {
  it('a chat link has the colour of the text around it, a faint underline and its icon in the same colour', () => {
    const el = mount(markdownHtml('Mehr bei [OrbitBot](https://github.com/x/y) und https://orbitbot.invalid/seite.', { sourceChips: true }));
    const [mark, globe] = el.querySelectorAll('a.markdown__link');
    const text = css(el.querySelector('p')).color;
    expect(css(mark).color).toBe(text);
    expect(css(mark).textDecorationLine).toBe('underline');
    expect(css(mark.querySelector('[data-slot="markdown-link-icon"]')).color).toBe(text);
    expect(css(globe.querySelector('[data-slot="markdown-link-icon"]')).color).toBe(text);
  });

  it('in a coloured bubble the link and its icon take the bubble\'s own text colour', () => {
    const el = mount(`<div style="color: rgb(10, 200, 30)">${markdownHtml('Hier https://orbitbot.invalid/seite', { sourceChips: true })}</div>`);
    el.firstElementChild.style.color = 'inherit';
    const link = el.querySelector('a.markdown__link');
    expect(css(link).color).toBe('rgb(10, 200, 30)');
    expect(css(link.querySelector('[data-slot="markdown-link-icon"]')).color).toBe('rgb(10, 200, 30)');
  });
});

describe('lists, inline code, task boxes', () => {
  it('numbers are grey, bullets a lighter grey, nested bullets hollow', () => {
    const el = mount(markdownHtml('- a\n  - b\n\n1. eins\n2. zwei'));
    expect(css(el.querySelector('ol > li'), '::marker').color).toBe(resolved('var(--muted)'));
    expect(css(el.querySelector('ul > li'), '::marker').color).toBe(resolved('color-mix(in oklab, var(--muted) 40%, transparent)'));
    expect(css(el.querySelector('ul ul')).listStyleType).toBe('circle');
  });

  it('inline code sits on the soft fill in the text colour and the mono font', () => {
    const code = mount(markdownHtml('Ein `Code` im Satz')).querySelector('.markdown__inline-code');
    expect(css(code).backgroundColor).toBe(resolved('var(--default)', 'backgroundColor'));
    expect(css(code).color).toBe(resolved('var(--foreground)'));
    expect(css(code).fontFamily).toBe(css(mount('<code>x</code>')).fontFamily);
  });

  it('a done task box is filled in the Orbi colour and its tick is cut out, so it reads on light Orbi colours too', () => {
    const el = mount(`<div style="--link-accent: rgb(233, 153, 58)">${markdownHtml('- [x] fertig\n- [ ] offen')}</div>`);
    const box = el.querySelector('.task-list-item > input:checked');
    expect(css(box).backgroundColor).toBe('rgb(233, 153, 58)');
    expect(css(box).backgroundImage).toBe('none'); // no white tick painted on the fill
    expect(css(box).maskImage).toMatch(/linear-gradient.*url\(/);
  });

  it('in the user\'s coloured bubble the done box takes the bubble\'s text colour, so the cut-out tick shows the bubble', () => {
    const el = mount(`<div class="chat-view" data-color="pink"><div class="chat-bubble user" style="color: rgb(255, 255, 255)">${markdownHtml('- [x] fertig')}</div></div>`);
    const box = el.querySelector('.task-list-item > input:checked');
    expect(css(box).backgroundColor).toBe('rgb(255, 255, 255)');
    expect(css(box).maskImage).toMatch(/linear-gradient.*url\(/);
  });
});

describe('code block buttons', () => {
  it('both floating buttons sit on the block\'s own surface, wrap on keeps its fill', () => {
    const el = mount(markdownHtml(`\`\`\`js\nconst x = "${'a'.repeat(200)}";\n\`\`\``));
    const block = el.querySelector('.code-block');
    const surface = css(block).backgroundColor;
    const copy = block.querySelector('.code-block__tools--floating > .code-block__copy-button');
    const wrap = block.querySelector('.code-block__tools--floating > .code-block__wrap-button');
    expect(wrap).not.toBeNull();
    expect(css(copy).backgroundColor).toBe(surface);
    expect(css(wrap).backgroundColor).toBe(surface);
    wrap.setAttribute('aria-pressed', 'true');
    for (const animation of wrap.getAnimations()) animation.finish();
    expect(css(wrap).backgroundColor).toBe(surface);
    expect(fill(wrap)).toBe(token('--default', wrap));
  });

  // The fill lies on the surface as an inset shadow (a colour that fades), not as a gradient layer (an image that snaps).
  const fill = button => /inset/.test(css(button).boxShadow) ? css(button).boxShadow.match(/(rgba?\([^)]*\)|lab\([^)]*\)|oklch\([^)]*\)|color\([^)]*\))[^,]*inset\s*$/)?.[1] : null;
  const token = (name, element) => { const probe = document.createElement('i'); probe.style.color = `var(${name})`; element.append(probe); const value = css(probe).color; probe.remove(); return value; };
  it('hover and press keep the button\'s own fill over the block\'s surface, and the fill fades', () => {
    const el = mount(markdownHtml(`\`\`\`js\nconst x = "${'a'.repeat(200)}";\n\`\`\``));
    const block = el.querySelector('.code-block');
    for (const button of block.querySelectorAll('.code-block__tools--floating > .button')) {
      const states = [['data-pressed', '--button-bg-pressed']];
      if (matchMedia('(hover: hover)').matches) {
        states.push(['data-hovered', '--button-bg-hover']);
        expect(css(button).transitionProperty, button.className).toMatch(/box-shadow/);
      }
      for (const [state, fillToken] of states) {
        button.setAttribute(state, 'true');
        expect(css(button).backgroundImage, button.className).toBe('none');
        expect(css(button).backgroundColor, button.className).toBe(css(block).backgroundColor);
        for (const animation of button.getAnimations()) animation.finish(); // the fill fades: read where it ends
        expect(fill(button), `${button.className} ${state}`).toBe(token(fillToken, button));
        button.removeAttribute(state);
      }
    }
  });
});

describe('what is wider than its place shows it', () => {
  const frame = () => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)));
  const wide = `| ${'Spalte | '.repeat(9)}\n| ${'--- | '.repeat(9)}\n| ${'Wert | '.repeat(9)}`;
  const narrow = text => { const el = mount(`<div class="chat-bubble bot">${markdownHtml(text)}</div>`); el.style.width = '320px'; return el; };
  it('B008, B020: a wide table fades and its arrow brings the last column, also in the header row of a long one', async () => {
    const el = narrow(wide), table = el.querySelector('[data-slot="markdown-table"]');
    await frame();
    const [back, next] = el.querySelectorAll('.scroll-go');
    expect(css(table).maskImage).toMatch(/linear-gradient/);
    expect([back.hidden, next.hidden]).toEqual([true, false]);
    expect(next.getBoundingClientRect().top - table.getBoundingClientRect().top).toBeLessThan(10);
    document.documentElement.dataset.motion = 'reduce';
    for (let n = 0; n < 9 && !next.hidden; n++) { next.click(); await frame(); }
    delete document.documentElement.dataset.motion;
    expect(table.scrollWidth - table.clientWidth - table.scrollLeft).toBeLessThan(8);
    expect([back.hidden, next.hidden]).toEqual([false, true]);
  });
  it('a table that fits has neither, and one that grows while it is written gets both', async () => {
    const el = narrow('| a | b |\n| --- | --- |\n| 1 | 2 |'), table = el.querySelector('[data-slot="markdown-table"]');
    await frame();
    expect(css(table).maskImage).toBe('none');
    expect(el.querySelector('.scroll-go')).toBeNull();
    table.querySelector('tr').insertAdjacentHTML('beforeend', '<th>Spalte</th>'.repeat(9));
    await frame();
    expect(table.classList.contains('has-after')).toBe(true);
  });
  it('one hidden letter is enough for the fade', async () => {
    let box, size = 20;
    do box = narrow(`\`\`\`js\nlet a = '${'x'.repeat(size++)}';\n\`\`\``).querySelector('.code-block__code'); while (box.scrollWidth <= box.clientWidth && size < 200);
    await frame();
    expect(box.scrollWidth).toBeGreaterThan(box.clientWidth);
    expect(box.scrollWidth - box.clientWidth).toBeLessThan(8);
    expect(css(box).maskImage).toMatch(/linear-gradient/);
  });
  it('a file name, path or address in a table gets no hyphen of its own, a long word does', () => {
    const el = mount('<div class="blk-table"><table><tr><td></td></tr></table></div>'), cell = el.querySelector('td');
    for (const name of ['video_export_final.mov', 'Bilder/Urlaub', 'plan.md', 'anna@example.com', 'a_<b>_c']) {
      cell.innerHTML = escName(`Datei ${name}`);
      expect(cell.textContent).toBe(`Datei ${name}`);
      expect(cell.querySelector('b')).toBeNull();
      expect(css(cell.querySelector('.as-is')).hyphens, name).toBe('none');
    }
    cell.innerHTML = escName('Wohnungsgeberbescheinigung für 3.500 € z.B. am 3. Mai');
    expect(cell.querySelector('.as-is')).toBeNull();
    expect(css(cell).hyphens).toBe('auto');
    const chip = narrow('| a |\n| --- |\n| `ein_langer_name` und plan.md |');
    for (const part of chip.querySelectorAll('td :is(code, [data-slot="markdown-path"])')) expect(css(part).hyphens).toBe('none');
  });
  it('B010: a long line of code fades, a short one does not', async () => {
    const el = narrow('```bash\nvenv/bin/python -m pip install pygame-ce && venv/bin/python spiel.py\n```\n\n```bash\nls\n```');
    await frame();
    expect([...el.querySelectorAll('.code-block__code')].map(box => css(box).maskImage !== 'none')).toEqual([true, false]);
  });
  it('B012, B050, B066: the line of a working Orbi ends with "…" in its own box, nothing around it cuts first', () => {
    const el = mount(`<div class="chat-live"><span class="chat-live-text">${textShimmerHtml('Ich vergleiche leise kabellose Mäuse für Linkshänder in vielen Shops')}</span></div>`);
    el.style.width = '200px';
    for (const layer of el.querySelectorAll('.text-shimmer__text, .text-shimmer__highlight')) {
      expect(layer.scrollWidth).toBeGreaterThan(layer.clientWidth);
      expect(css(layer).textOverflow).toBe('ellipsis');
    }
    const line = el.querySelector('.chat-live-text');
    expect(line.scrollWidth).toBeLessThanOrEqual(line.clientWidth);
  });
});

describe('a message that is only a table (chat.css)', () => {
  const entry = role => mount(`<article class="chat-entry"><div class="chat-bubble ${role}">${markdownHtml('| a | b |\n| --- | --- |\n| 1 | 2 |')}</div></article>`);
  it('an answer takes the full width, the user\'s own bubble keeps its place and its tint', () => {
    const bot = entry('bot');
    expect(css(bot.querySelector('.chat-bubble')).alignSelf).toBe('stretch');
    const user = entry('user');
    expect(css(user.querySelector('.chat-bubble')).alignSelf).not.toBe('stretch');
    expect(css(user.querySelector('[data-slot="markdown-table"]')).backgroundColor).not.toBe('rgba(0, 0, 0, 0)');
  });
});
