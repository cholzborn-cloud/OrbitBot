import { describe, expect, it } from 'vitest';

// Round 2 (design): structural checks on the shared CSS, so the "one look" rules cannot drift apart again.
const css = import.meta.glob('../../../crates/server/assets/**/*.css', { query: '?raw', import: 'default', eager: true });
const files = Object.entries(css).map(([path, text]) => [path.split('/assets/')[1], text.replace(/\/\*[\s\S]*?\*\//g, '')]);
const rules = [];
for (const [file, text] of files) for (const match of text.matchAll(/([^{}@]+)\{([^{}]*)\}/g)) rules.push({ file, selector: match[1].trim(), body: match[2] });

describe('menus (.pop) stay hidden until .open', () => {
  it('no rule whose subject is a .pop (without .open) sets a visible display: a persistent menu would never hide', () => {
    const subject = selector => selector.split(',').some(part => /\.pop(?![\w-])/.test(part.trim().split(/[\s>+~]+/).pop()) && !/\.open|:not\(|\[hidden\]/.test(part));
    const bad = rules.filter(rule => subject(rule.selector) && ((rule.body.match(/(?:^|[;\s])display\s*:\s*([a-z-]+)/) || [])[1] ?? 'none') !== 'none');
    expect(bad.map(rule => `${rule.file}: ${rule.selector}`)).toEqual([]);
  });
});

describe('the page stays fast while an Orbi moves', () => {
  it('no rule asks body or html what is somewhere inside them: Chromium would check the whole chat again at every frame', () => {
    const bad = rules.filter(rule => rule.selector.split(',').some(part => /^(?:html|body|:root)[^\s>+~]*:has\(/.test(part.trim())));
    expect(bad.map(rule => `${rule.file}: ${rule.selector}`)).toEqual([]);
  });
});

describe('the chat stays fast when rows come and go', () => {
  it('no rule asks a neighbour in the feed what stands in it: WebKit looked through the feed for every row', () => {
    // The mark on the entry itself (chat.js markBoxes) answers it. A question about the entry's own content is fine.
    const bad = rules.filter(rule => /\.chat-entry:has\([^{]*\) \+ \.chat-entry|\.chat-entry:has\(\+ \.chat-entry >|:has\(\+ \.chat-hover\)|#chatColumn > :has\(/.test(rule.selector));
    expect(bad.map(rule => `${rule.file}: ${rule.selector}`)).toEqual([]);
  });
});

describe('a variant is not undone by its own base', () => {
  it('no rule of `.x--variant` stands before a rule of `.x` that sets the same property: the later one would win', () => {
    const props = body => new Map(body.split(';').map(line => line.split(/:(.*)/s)).filter(([, value]) => value).map(([name, value]) => [name.trim(), value.trim()]));
    // Rules inside @media or @container are meant to win over both.
    const top = text => { let out = '', depth = 0, at = -1; for (const ch of text) { if (ch === '@' && !depth) at = 0; if (at < 0) out += ch; if (ch === '{') depth++; else if (ch === '}') { depth--; if (!depth) at = -1; } else if (ch === ';' && !depth) at = -1; } return out; };
    const plain = files.flatMap(([file, text]) => [...top(text).matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(match => ({ file, selector: match[1].trim(), body: match[2] })));
    const single = plain.flatMap((rule, at) => rule.selector.split(',').map(part => /^\.([\w-]+)$/.exec(part.trim())?.[1]).filter(Boolean).map(name => ({ name, at, file: rule.file, props: props(rule.body) })));
    const bad = [];
    for (const variant of single.filter(rule => /\w--\w/.test(rule.name))) {
      const base = variant.name.replace(/--.*$/, '');
      for (const later of single) if (later.name === base && later.file === variant.file && later.at > variant.at) for (const [name, value] of variant.props) if (later.props.has(name) && later.props.get(name) !== value) bad.push(`${variant.file}: .${variant.name} { ${name} }`);
    }
    expect(bad).toEqual([]);
  });
});

describe('one dialog, one menu, one slider', () => {
  it('there is exactly one rule that sizes the base .dialog and no per-feature width rule', () => {
    const widths = rules.filter(rule => /(^|,)\s*\.dialog(\.[a-z-]+)*\s*$/.test(rule.selector) && /(^|[;\s])width\s*:/.test(rule.body));
    expect(widths.map(rule => rule.selector).sort()).toEqual(['.dialog', '.dialog.free', '.dialog.medium', '.dialog.wide']);
  });

  it('only orbitbot.css and tokens.css define the colour of a menu, the radius of a dialog and the slider fill', () => {
    for (const [file, text] of files) {
      if (file === 'orbitbot.css' || file === 'core/tokens.css') continue;
      expect(text, `${file} re-styles .pop`).not.toMatch(/\.pop\s*\{[^}]*(background|border-radius|box-shadow)/);
      expect(text, `${file} defines its own slider`).not.toMatch(/\.(oo-)?slider\s*\{/);
    }
  });

  it('the avatar pastels exist once (tokens.css) and nowhere as hex', () => {
    for (const [file, text] of files) {
      if (file === 'core/tokens.css') continue;
      expect(text, file).not.toMatch(/#(b4d2f3|b7d9c2|edc3da|d4c2f2|edcfad)/i);
    }
  });

  it('nothing animates a layout property of the shell (.app columns, sidebar width by transition, slider width/height)', () => {
    for (const rule of rules) {
      if (/^\.app\b|^\.side\b|\.tab-slider|\.loading-bar i/.test(rule.selector)) {
        const transition = (rule.body.match(/transition\s*:[^;]*/) || [''])[0];
        expect(transition, `${rule.file}: ${rule.selector}`).not.toMatch(/\b(width|height|left|right|grid-template-columns)\b/);
      }
    }
  });
});

describe('the app styles round through the radius tokens', () => {
  it('app CSS outside core/ writes a full rounding as var(--radius-voll), not a hard 999px (core/ keeps the HeroUI values)', () => {
    const bad = rules.filter(rule => !rule.file.startsWith('core/') && /border-radius\s*:[^;]*\b9{3,}px/.test(rule.body));
    expect(bad.map(rule => `${rule.file}: ${rule.selector}`)).toEqual([]);
  });
});
