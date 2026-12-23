import { afterAll, afterEach, beforeAll, describe, expect, it } from 'vitest';
import tokens from '../../../crates/server/assets/core/tokens.css?raw';
import heroui from '../../../crates/server/assets/core/heroui.css?raw';
import codeBlock from '../../../crates/server/assets/core/code-block.css?raw';
import markdown from '../../../crates/server/assets/core/markdown.css?raw';
import chat from '../../../crates/server/assets/chat.css?raw';
import { markdownHtml } from '../../../crates/server/assets/core/markdown.js';

// How the text building blocks of an answer look (the maintainer's choice): the computed styles, so a rule that is lost
// or too narrow shows up here.
let style;
beforeAll(() => { style = document.createElement('style'); style.textContent = [tokens, heroui, codeBlock, markdown, chat].join('\n'); document.head.append(style); });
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
