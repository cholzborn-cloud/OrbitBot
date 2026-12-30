import { afterEach, describe, expect, it, vi } from 'vitest';
import { createMarkdown, markdownHtml, pathChipHtml, parseBlocks, repairMarkdown, inlineMarkdown, bindMarkdown, plainPreview, siteName } from '../../../crates/server/assets/core/markdown.js';

afterEach(() => { document.body.innerHTML = ''; delete document.documentElement.dataset.motion; });
const mount = html => { document.body.innerHTML = html; return document.body.firstElementChild; };

describe('markdown markup (HeroUI anatomy)', () => {
  it('keeps a link whole when its address holds brackets', () => {
    const url = 'https://www.kfw.de/Heizungsf%C3%B6rderung-(458)/';
    const el = mount(markdownHtml(`Zuschuss ([KfW](${url})). Ende.`));
    expect(el.querySelector('a').getAttribute('href')).toBe(url);
    expect(el.textContent).toBe('Zuschuss (KfW). Ende.');
    expect(plainPreview(`Siehe [KfW](${url}).`)).toBe('Siehe KfW.');
  });

  it('wraps every block in .markdown__block inside .markdown', () => {
    const el = mount(markdownHtml('# Title\n\nText with `code`.\n\n- a\n- b'));
    expect(el.matches('.markdown[data-slot="markdown"][data-markdown]')).toBe(true);
    const blocks = el.querySelectorAll(':scope > .markdown__block[data-slot="markdown-block"]');
    expect(blocks.length).toBe(3);
    expect(blocks[0].firstElementChild.tagName).toBe('H1');
    expect(el.querySelector('code.markdown__inline-code').textContent).toBe('code');
    expect(el.querySelectorAll('ul > li').length).toBe(2);
  });

  it('fenced code becomes a code block without a header, the copy button floats in its corner', () => {
    const el = mount(markdownHtml('```tsx\n<A b="c" />\n```'));
    expect(el.querySelector('.code-block').dataset.language).toBe('tsx');
    expect(el.querySelector('.code-block__header, .markdown__code-language')).toBeNull();
    expect(el.querySelector('.code-block > .code-block__tools--floating > .code-block__copy-button')).not.toBeNull();
    expect(mount(markdownHtml('$ npm run check')).querySelector('.code-block__tools--floating .code-block__copy-button')).not.toBeNull();
    expect(el.querySelector('.code-block__code code').textContent).toBe('<A b="c" />');
  });

  it('keeps the chat parser rules: tables with alignment, tasks, nested lists, quotes, rules, the one-item date rule', () => {
    const el = mount(markdownHtml('| a | b |\n|:-:|--:|\n| 1 | 2 |\n\n- [x] done\n- [ ] open\n- top\n  - inner\n    1. third\n\n> quote\n\n---\n\n12. bis 23. Juli'));
    expect(el.querySelector('th').dataset.align).toBe('center');
    expect(el.querySelectorAll('td')[1].dataset.align).toBe('right');
    expect(el.querySelector('[style]')).toBeNull(); // the app's CSP blocks inline style attributes
    expect(el.querySelector('ul.contains-task-list > li.task-list-item > input[type="checkbox"][checked][disabled]')).not.toBeNull();
    expect(el.querySelector('ul > li > ul > li > ol > li').textContent).toBe('third');
    expect(el.querySelector('blockquote p').textContent).toBe('quote');
    expect(el.querySelector('hr')).not.toBeNull();
    expect(el.querySelector('ol[start="12"]')).toBeNull();
    expect([...el.querySelectorAll('p')].pop().textContent).toBe('12. bis 23. Juli');
  });

  it('links: https and mailto only, new tab; unsafe schemes stay text; everything is escaped', () => {
    const html = inlineMarkdown('[ok](https://a.example) [bad](javascript:alert(1)) <img src=x> https://b.example/x.');
    const host = mount(`<p>${html}</p>`);
    const links = host.querySelectorAll('a');
    expect(links.length).toBe(2);
    expect(links[0].getAttribute('rel')).toBe('noopener noreferrer');
    expect(links[0].target).toBe('_blank');
    expect(links[1].getAttribute('href')).toBe('https://b.example/x');
    expect(host.querySelector('img')).toBeNull();
  });

  it('file paths become path chips; sourceChips turns bare URLs into the site name in accent text, no chip', () => {
    const el = mount(markdownHtml('See `src/main.rs:12` and [plan](datei:docs/plan.md) at https://heroui.com', { sourceChips: true }));
    const chips = el.querySelectorAll('[data-slot="markdown-path"]');
    expect(chips.length).toBe(2);
    expect(chips[0].dataset.path).toBe('src/main.rs');
    expect(chips[0].getAttribute('role')).toBe('button');
    const link = el.querySelector('a.markdown__link');
    expect(link.textContent).toBe('Heroui');
    expect(link.getAttribute('href')).toBe('https://heroui.com/');
    expect(el.querySelector('.chat-source')).toBeNull();
    expect(mount(markdownHtml('`src/main.rs`', { paths: false })).querySelector('[data-slot="markdown-path"]')).toBeNull();
  });
});

it('a chat link shows only the site name, a Markdown link its own words', () => {
  expect(siteName('https://www.amazon.de/dp/B0?tag=x')).toBe('Amazon');
  expect(siteName('https://news.bbc.co.uk/a')).toBe('Bbc');
  expect(siteName('https://docs.rs/serde')).toBe('Docs');
  expect(siteName('http://amazon.de')).toBe('');
  expect(siteName('https://www.münchen.de/rathaus')).toBe('München');
  expect(siteName('https://anna.github.io/blog')).toBe('Anna');
  expect(siteName('https://github.com/anna')).toBe('Github');
  expect(siteName('https://user:pw@shop.example.com:8443/x')).toBe('Example');
  expect(siteName('https://amazon.com.br/x')).toBe('Amazon');
  // The label names the host the browser opens, never one written before a \\ or an @.
  expect(siteName('https://amazon.de@evil.com/x')).toBe('Evil');
  expect(siteName('https://evil.com\\@amazon.de/x')).toBe('Evil');
  expect(siteName('https://x@amazon.com@3627733000/')).toBe('216.58.208.8');
  // A look-alike letter from another script shows the whole host the browser uses, not "Аmazon".
  expect(siteName('https://\u0430mazon.de/x')).toBe('xn--mazon-3ve.de');
  expect(siteName('https://xn--mnchen-3ya.de/')).toBe('xn--mnchen-3ya.de');
  const el = mount(markdownHtml('Hier: [**Amazon** Angebot](https://www.amazon.de/dp/B0) und https://www.idealo.de/preis.', { sourceChips: true }));
  const links = [...el.querySelectorAll('a.markdown__link')];
  expect(links.map(link => link.textContent)).toEqual(['Amazon Angebot', 'Idealo']);
  expect(links[1].getAttribute('href')).toBe('https://www.idealo.de/preis');
  expect(el.textContent).not.toContain('idealo.de');
});

it('a Markdown link whose words are an address shows the site name of the link itself', () => {
  const text = (markdown) => [...mount(markdownHtml(markdown, { sourceChips: true })).querySelectorAll('a.markdown__link')].map(link => link.textContent);
  expect(text('Quellen: [learn.chatgpt.com](https://learn.chatgpt.com/x), [testingcatalog](https://www.testingcatalog.com/y)')).toEqual(['Chatgpt', 'testingcatalog']);
  expect(text('[Space.com](https://www.space.com/a) und [https://www.amazon.de/dp/B0](https://www.amazon.de/dp/B0)')).toEqual(['Space', 'Amazon']);
  // Words that name another site than the link opens show the site it opens.
  expect(text('[**amazon.de**](https://evil.com/x)')).toEqual(['Evil']);
  // A name with a dot stays a name.
  expect(text('[Node.js](https://nodejs.org/en) und [etwa 3,8 Zentimeter](https://www.livescience.com/x)')).toEqual(['Node.js', 'etwa 3,8 Zentimeter']);
  // Without site names (a reply to another Orbi) the words stay as written.
  expect([...mount(markdownHtml('[learn.chatgpt.com](https://learn.chatgpt.com/x)')).querySelectorAll('a')].map(link => link.textContent)).toEqual(['learn.chatgpt.com']);
});

it('table alignment comes from markdown.css', async () => {
  document.head.insertAdjacentHTML('beforeend', '<link rel="stylesheet" href="/crates/server/assets/core/markdown.css">');
  await Promise.all([...document.querySelectorAll('link[rel="stylesheet"]')].map(link => link.sheet || new Promise((resolve, reject) => { link.onload = resolve; link.onerror = reject; })));
  const el = mount(markdownHtml('| a | b |\n|:-:|--:|\n| 1 | 2 |'));
  expect(getComputedStyle(el.querySelector('th')).textAlign).toBe('center');
  expect(getComputedStyle(el.querySelectorAll('td')[1]).textAlign).toBe('right');
});

it('a heading after a paragraph or list sits closer to its own part than to the one above', async () => {
  document.head.insertAdjacentHTML('beforeend', '<link rel="stylesheet" href="/crates/server/assets/core/tokens.css"><link rel="stylesheet" href="/crates/server/assets/core/markdown.css">');
  await Promise.all([...document.querySelectorAll('link[rel="stylesheet"]')].map(link => link.sheet || new Promise((resolve, reject) => { link.onload = resolve; link.onerror = reject; })));
  for (const source of ['Erster Teil.\n\n### Stimmung\n\nZweiter Teil.', '- eins\n- zwei\n\n## Ausklang\n\nDritter Teil.']) {
    const el = mount(markdownHtml(source));
    const [before, heading, after] = [...el.querySelectorAll('.markdown__block')].map(block => block.getBoundingClientRect());
    const above = heading.top - before.bottom, below = after.top - heading.bottom;
    expect(above, source).toBeGreaterThan(below);
  }
});

describe('streaming', () => {
  it('parseBlocks keys each block by its source', () => {
    expect(parseBlocks('a\n\nb').map(block => block.src)).toEqual(['a', 'b']);
  });

  it('only re-renders blocks whose source changed (memoized)', () => {
    const answer = createMarkdown({ text: '# Title\n\nFirst', streaming: true });
    document.body.append(answer.el);
    const heading = answer.el.querySelector('h1').closest('.markdown__block');
    answer.append(' paragraph');
    expect(answer.el.querySelector('h1').closest('.markdown__block')).toBe(heading);
    expect(answer.el.querySelectorAll('.markdown__block')[1].textContent).toContain('First paragraph');
    answer.append('\n\n- item');
    expect(answer.el.querySelector('h1').closest('.markdown__block')).toBe(heading);
    expect(answer.el.querySelectorAll('.markdown__block').length).toBe(3);
    answer.setText('# Title');
    expect(answer.el.querySelectorAll('.markdown__block').length).toBe(1);
    expect(answer.text()).toBe('# Title');
  });

  it('shows a caret and aria-busy while streaming, none after', () => {
    const answer = createMarkdown({ text: 'Hello', streaming: true });
    document.body.append(answer.el);
    expect(answer.el.querySelector('p [data-slot="markdown-caret"]')).not.toBeNull();
    expect(answer.el.getAttribute('aria-busy')).toBe('true');
    answer.setStreaming(false);
    expect(answer.el.querySelector('[data-slot="markdown-caret"]')).toBeNull();
    expect(answer.el.getAttribute('aria-busy')).toBe('false');
    expect(createMarkdown({ text: 'x', streaming: true, caret: false }).el.querySelector('[data-slot="markdown-caret"]')).toBeNull();
  });

  it('repairs half-written markdown', () => {
    expect(repairMarkdown('so **bold')).toBe('so **bold**');
    expect(repairMarkdown('a `co')).toBe('a `co`');
    expect(repairMarkdown('see [docs](https://x')).toBe('see docs');
    expect(repairMarkdown('```js\nlet a')).toBe('```js\nlet a');
    const answer = createMarkdown({ text: 'so **bold', streaming: true });
    expect(answer.el.querySelector('strong').textContent).toBe('bold');
  });

  // B035: "I *went** to the cinema": the corrected sentence of a pupil stood there with raw stars.
  it('puts bold into italics and the other way round, without a raw star', () => {
    const cases = {
      '*Yesterday I **went** to the cinema … happy.*': '<em>Yesterday I <strong>went</strong> to the cinema … happy.</em>',
      '*We **watched** it and **go** next **week.***': '<em>We <strong>watched</strong> it and <strong>go</strong> next <strong>week.</strong></em>',
      '**a *b* c**': '<strong>a <em>b</em> c</strong>',
      '**a *b***': '<strong>a <em>b</em></strong>',
      '***beides***': '<strong><em>beides</em></strong>',
      '***a** b*': '<em><strong>a</strong> b</em>',
      '***a* b**': '<strong><em>a</em> b</strong>',
      '_a __b__ c_': '<em>a <strong>b</strong> c</em>',
      '__a _b___': '<strong>a <em>b</em></strong>',
      '**a _b_ ~~c~~ d**': '<strong>a <em>b</em> <s>c</s> d</strong>',
      '~~a **b** c~~': '<s>a <strong>b</strong> c</s>',
      '*a `x*y` **b***': '<em>a <code class="markdown__inline-code">x*y</code> <strong>b</strong></em>',
      // B060: bold inside a word inside italics, the raw stars stood in the sentence.
      '*Puella**e** in horto rosas carp**unt**.*': '<em>Puella<strong>e</strong> in horto rosas carp<strong>unt</strong>.</em>',
      '**Wort*teil* und *mehr*es**': '<strong>Wort<em>teil</em> und <em>mehr</em>es</strong>',
      '_puell**ae** und **ros**as_': '<em>puell<strong>ae</strong> und <strong>ros</strong>as</em>',
      '*(**Fett**)*, *„**Zitat**“*': '<em>(<strong>Fett</strong>)</em>, <em>„<strong>Zitat</strong>“</em>',
      '**Hinweis:**Text und *so*': '<strong>Hinweis:</strong>Text und <em>so</em>',
      '*a**b*': '<em>a**b</em>',
      '*a <b>**x**</b><img src=x onerror=alert(1)>y**z** <i>*': '<em>a &lt;b&gt;<strong>x</strong>&lt;/b&gt;&lt;img src=x onerror=alert(1)&gt;y<strong>z</strong> &lt;i&gt;</em>',
      '*a* und **b**, *c **d***': '<em>a</em> und <strong>b</strong>, <em>c <strong>d</strong></em>',
    };
    for (const [text, html] of Object.entries(cases)) expect(inlineMarkdown(text), text).toBe(html);
    expect(plainPreview('*Yesterday I **went** to the **cinema.***')).toBe('Yesterday I went to the cinema.');
  });

  it('leaves marks that are no emphasis as they are', () => {
    for (const text of ['2 * 3 * 4', '5 ** 2', 'snake_case_name', '__init', 'a * b', '*.js und *.css', 'Note 2* offen', '****'])
      expect(inlineMarkdown(text, { paths: false }), text).toBe(text);
    expect(inlineMarkdown('\\*kein Kursiv\\*')).toBe('*kein Kursiv*');
    expect(inlineMarkdown('**a *b**')).toBe('<strong>a *b</strong>');
    expect(inlineMarkdown('*a **b*')).toBe('<em>a **b</em>');
  });

  it('a long text full of marks is drawn at once', () => {
    const start = performance.now();
    for (const text of ['a *b '.repeat(20000), '*'.repeat(20000), 'a **b *c '.repeat(10000), `${'*'.repeat(500)}a`, 'a *b* **c** '.repeat(5000)]) { inlineMarkdown(text); repairMarkdown(text); }
    expect(performance.now() - start).toBeLessThan(2000);
  });

  it('never flashes a raw mark while an answer is being written', () => {
    const texts = [
      '*Puella**e** in horto rosas carp**unt**.* Die **Mäd*chen*** pflücken.', '**Wort*teil* und *mehr*es**',
      '*Yesterday I **went** to the cinema, and it was **great.*** So **good**.', 'Das ist ***sehr* wichtig** und ***noch** mehr*.', '_Ich **war** da_ und __hier _auch___ ~~nie *mehr*~~.',
      '- **Erstens:** *a **b***\n- *Zweitens **c** d*\n- **drittens**', '> *Zitat **fett***\n> weiter **so**', '## *Kopf **fett***\nText *kursiv **fett***',
      '| **A** | *B **c*** |\n| --- | --- |\n| *d **e*** | **f** |', '1. *a **b***\n2. **c *d***', '`a*b` und *k `c**d` **e***',
    ];
    for (const text of texts) for (let end = 1; end <= text.length; end++) {
      const part = text.slice(0, end), el = mount(markdownHtml(repairMarkdown(part), { paths: false }));
      el.querySelectorAll('code').forEach(code => code.remove());
      expect(el.textContent, JSON.stringify(part)).not.toMatch(/[*_~`]/);
    }
  });

  it('new blocks fade in while streaming, not with reduced motion', () => {
    const answer = createMarkdown({ text: 'a', streaming: true });
    document.body.append(answer.el);
    answer.append('\n\nb');
    expect(answer.el.lastElementChild.dataset.entering).toBe('true');
    document.documentElement.dataset.motion = 'reduce';
    answer.append('\n\nc');
    expect(answer.el.lastElementChild.dataset.entering).toBeUndefined();
  });
});

describe('copy behaviour', () => {
  it('a path chip copies on click and on Enter, then shows the result and resets', async () => {
    const onCopy = vi.fn();
    const answer = createMarkdown({ text: 'Open `docs/api.md`', onCopy });
    document.body.append(answer.el);
    const chip = answer.el.querySelector('[data-slot="markdown-path"]');
    chip.click();
    await vi.waitFor(() => expect(onCopy).toHaveBeenCalledWith('path', 'docs/api.md', expect.any(Boolean)));
    expect(chip.dataset.copied).toMatch(/true|false/);
    expect(chip.querySelector('[data-slot="markdown-path-ok"]')).not.toBeNull();
    chip.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await vi.waitFor(() => expect(onCopy).toHaveBeenCalledTimes(2));
    chip.dispatchEvent(new KeyboardEvent('keydown', { key: 'a', bubbles: true }));
    await new Promise(resolve => setTimeout(resolve, 30));
    expect(onCopy).toHaveBeenCalledTimes(2);
  });

  it('bindMarkdown handles code copy in HTML strings and cleans up', async () => {
    document.body.innerHTML = `<div id="feed">${markdownHtml('```\nls\n```')}</div>`;
    const feed = document.getElementById('feed'), onCopy = vi.fn();
    const off = bindMarkdown(feed, { onCopy });
    feed.querySelector('.code-block__copy-button').click();
    await vi.waitFor(() => expect(onCopy).toHaveBeenCalledWith('code', 'ls', expect.any(Boolean)));
    off();
    feed.querySelector('.code-block__copy-button').click();
    await new Promise(resolve => setTimeout(resolve, 30));
    expect(onCopy).toHaveBeenCalledTimes(1);
  });
});

describe('every path form is the same chip', () => {
  it('bare /orbitbot, inline code and datei: give the identical chip', () => {
    const bare = markdownHtml('Ordner /orbitbot/workspace/features/ liegt dort');
    expect(bare).toContain('data-path="/orbitbot/workspace/features/"');
    const chip = pathChipHtml('/orbitbot/workspace/features/');
    expect(bare).toContain(chip);
    expect(markdownHtml('`/orbitbot/workspace/features/`')).toContain(chip);
    expect(markdownHtml('[x](datei:/orbitbot/workspace/features/)')).toContain(pathChipHtml('/orbitbot/workspace/features/', 'x'));
    expect(chip).toMatch(/role="button"[^>]*title="[^"]+" aria-label="Pfad kopieren: /);
  });
});

it('a chat link carries the site icon: a mark for known sites, a kept favicon with a globe beneath for others', () => {
  const el = mount(markdownHtml('[OrbitBot](https://github.com/x/y), https://www.amazon.de/dp/B0 und https://example.org/a', { sourceChips: true }));
  const icons = [...el.querySelectorAll('a.markdown__link > [data-slot="markdown-link-icon"]')];
  expect(icons).toHaveLength(3);
  expect(icons[0].querySelector('svg.brand-logo')).not.toBeNull();
  expect(icons[2].querySelector('img[data-logo]').getAttribute('src')).toBe('/api/logos/example.org?cached=1'); // only what the server keeps: a link never makes it call the site
  expect(icons[2].querySelector('svg')).not.toBeNull();
  expect([...el.querySelectorAll('a.markdown__link')].map(link => link.textContent)).toEqual(['OrbitBot', 'Amazon', 'Example']);
});

describe('numbered lines keep their numbers', () => {
  // The number each item shows: li.value is only the attribute, without it the browser counts on from the one before.
  const values = text => [...mount(markdownHtml(text)).querySelectorAll('ol')].flatMap(list => {
    let next = list.start;
    return [...list.children].map(li => { const shown = li.value || next; next = shown + 1; return shown; });
  });
  it('shows dates as written, and counts a list of "1." on', () => {
    expect(values('3. Januar: A\n7. Januar: B\n12. Januar: C')).toEqual([3, 7, 12]);
    expect(values('31. Dezember: A\n1. Januar: B')).toEqual([31, 1]);
    expect(values('3. a\n3. b')).toEqual([3, 3]);
    expect(values('1. a\n1. b\n1. c')).toEqual([1, 2, 3]);
    expect(mount(markdownHtml('1. a\n1. b')).querySelector('li[value]')).toBeNull();
    expect(values('1. a\n   - x\n2. b\n5. c')).toEqual([1, 2, 5]);
  });
});

describe('code blocks inside a list item', () => {
  const code = 'def f():\n\n    return 1';
  const source = '```py\n   def f():\n\n       return 1\n   ```';
  it.each(['1. a:\n   ' + source + '\n2. b', '- a:\n   ' + source + '\n- b'])('shows the block with its indent and a copy button: %s', text => {
    const el = mount(markdownHtml(text));
    expect(el.querySelectorAll('li').length).toBe(2);
    expect(el.querySelector('li .code-block code').textContent).toBe(code);
    expect(el.querySelector('li .code-block .code-block__copy-button')).not.toBeNull();
    expect(el.textContent).not.toContain('`');
  });
  it('keeps text after the block in the item, also while the fence is open', () => {
    const el = mount(markdownHtml('- a\n  ```\n  x\n  ```\n  danach\n- b'));
    const first = el.querySelector('li');
    expect(first.querySelector('.code-block')).not.toBeNull();
    expect(first.lastChild.textContent).toBe('danach');
    const open = mount(markdownHtml(repairMarkdown('- a\n  ```\n  **x')));
    expect(open.querySelector('li .code-block code').textContent).toBe('**x');
  });
});

describe('a code block right behind the list marker', () => {
  it.each([['- ```bash\n  npm i\n  ```\n- b\n\nDanach **wichtig**', 2], ['1. ```bash\n   npm i\n   ```\n2. b\n\nDanach **wichtig**', 2], ['1. ```bash\n   npm i\n   ```\n\nDanach **wichtig**', 1], ['- [ ] ```bash\n  npm i\n  ```\n- b\n\nDanach **wichtig**', 2]])('ends with its fence, the text after it stays text: %s', (text, items) => {
    const el = mount(markdownHtml(text));
    expect(el.querySelectorAll('li').length).toBe(items);
    expect(el.querySelectorAll('.code-block').length).toBe(1);
    expect(el.querySelector('li .code-block code').textContent).toBe('npm i');
    expect(el.querySelector('p strong').textContent).toBe('wichtig');
  });
  it('is left alone while it streams', () => {
    for (const text of ['- ```bash\n  echo **x', '- ```js title="a']) expect(repairMarkdown(text)).toBe(text);
    expect(repairMarkdown('- ```\n  x\n  ```\n- **b')).toBe('- ```\n  x\n  ```\n- **b**');
  });
});

describe('fence lines with more than the language', () => {
  it.each(['```js title="app.js"', '```js {1,3}', '```js src/app.js'])('%s stays one code block', fence => {
    const el = mount(markdownHtml(`${fence}\nconst a = 1;\n\`\`\`\n\nDanach **wichtig**`));
    expect(el.querySelectorAll('.code-block').length).toBe(1);
    expect(el.querySelector('.code-block').dataset.language).toBe('js');
    expect(el.querySelector('.code-block code').textContent).toBe('const a = 1;');
    expect(el.querySelector('p strong').textContent).toBe('wichtig');
  });
  it('closes only with as many marks as opened', () => {
    const el = mount(markdownHtml('````md\n```js\na\n```\n````\nx'));
    expect(el.querySelectorAll('.code-block').length).toBe(1);
    expect(el.querySelector('.code-block code').textContent).toBe('```js\na\n```');
    expect(el.querySelector('p').textContent).toBe('x');
    expect(repairMarkdown('````md\n```js\n**a')).toBe('````md\n```js\n**a');
  });
  it('loses no word of a line that only starts like a fence', () => {
    expect(mount(markdownHtml('```Hallo schöne Welt')).textContent).toContain('Hallo schöne Welt');
  });
});
