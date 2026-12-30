import { afterEach, describe, expect, it } from 'vitest';
import { markdownHtml, inlineMarkdown, parseBlocks, handleMarkdownEvent } from '../../../crates/server/assets/core/markdown.js';
import { codeBlockHtml, isDiff, isText, highlight } from '../../../crates/server/assets/core/code-block.js';
import markdownStyles from '../../../crates/server/assets/core/markdown.css?inline';

afterEach(() => { document.body.innerHTML = ''; });
const mount = html => { document.body.innerHTML = html; return document.body.firstElementChild; };
const chips = text => { const el = mount(`<p>${inlineMarkdown(text)}</p>`); return [...el.querySelectorAll('[data-slot="markdown-path"]')].map(chip => chip.dataset.path); };

const DIFF = '--- a/src/a.js\n+++ b/src/a.js\n@@ -1,3 +1,3 @@\n context\n-old line\n+new line\n context';

describe('diff blocks', () => {
  it('colours + and - lines, hunk headers and file headers; no folding', () => {
    const el = mount(markdownHtml(`\`\`\`diff\n${DIFF}\n\`\`\``));
    const kinds = [...el.querySelectorAll('.line')].map(line => [...line.classList].find(name => name.startsWith('line--')) || '');
    expect(kinds).toEqual(['line--meta', 'line--meta', 'line--hunk', '', 'line--del', 'line--add', '']);
    expect(el.querySelector('pre').dataset.diff).toBe('true');
    expect(el.querySelector('.code-block').dataset.language).toBe('diff');
    expect(el.querySelector('details, [data-folded]')).toBeNull();
  });
  it('an unlabeled block that looks like a unified diff is a diff; ordinary code is not', () => {
    expect(isDiff(DIFF, '')).toBe(true);
    expect(isDiff('diff --git a/x b/x\nindex 1..2\n', '')).toBe(true);
    expect(isDiff('@@ -1 +1 @@\n-a\n+b', 'plaintext')).toBe(true);
    expect(isDiff('- item\n+ other\n', '')).toBe(false);
    expect(isDiff('a -- b\n--- c', '')).toBe(false);
    expect(isDiff(DIFF, 'js')).toBe(false);
    const el = mount(markdownHtml(`\`\`\`\n${DIFF}\n\`\`\``));
    expect(el.querySelector('.line--add').textContent).toBe('+new line');
    expect(el.querySelector('.code-block').dataset.language).toBe('diff');
  });
  it('escapes diff text', () => {
    expect(highlight('+<b>x</b>', 'diff')).toContain('+&lt;b&gt;x&lt;/b&gt;');
  });
});

describe('words to copy are not code', () => {
  const letter = `Hey, spülst du bitte heute noch dein Geschirr? ${'Ich brauch die Küche auch. '.repeat(6)}Danke!`;
  it('B062, B068: a block without a language that holds words wraps, has no numbers and copies the same text', () => {
    for (const mark of ['', 'text', 'txt']) {
      const el = mount(markdownHtml(`\`\`\`${mark}\n${letter}\n${'eine Zeile\n'.repeat(6)}\`\`\``)), block = el.querySelector('.code-block');
      expect(block.dataset.wrap, mark).toBe('true');
      expect(block.querySelector('.code-block__wrap-button')).toBeNull();
      expect(block.querySelector('pre').dataset.numbers).toBeUndefined();
      expect(block.querySelector('[class^="tok-"]')).toBeNull();
      expect(block.querySelector('code').textContent).toBe(`${letter}\n${'eine Zeile\n'.repeat(5)}eine Zeile`);
    }
  });
  it('code, columns and drawings keep their lines', () => {
    for (const code of ['const a = 1;\nlet b', 'if (x) {', '<div class="a">', 'npm run check -- --all', 'Name      Preis\nZelt      59 €', '┌──┐\n│a │', '+---+\n| a |', '@@ -1,2 +1,2 @@\n-a\n+b', 'import os', 'let total = 1'])
      expect(isText(code), code).toBe(false);
    expect(isText('Hallo', 'python')).toBe(false);
    expect(isText('Name      Preis', 'text')).toBe(false);
    for (const words of [letter, 'let me know if Saturday works', '1. Frage\n   ja / nein', 'import duties are extra', 'Git kannst du später lernen']) expect(isText(words), words).toBe(true);
  });
});

describe('line numbers and wrapping', () => {
  const lines = count => Array.from({ length: count }, (_, i) => `line ${i + 1}`).join('\n');
  it('numbers only code over five lines, with the digit count as an attribute', () => {
    expect(mount(codeBlockHtml({ code: lines(5), language: 'js' })).querySelector('pre').dataset.numbers).toBeUndefined();
    const pre = mount(codeBlockHtml({ code: lines(6), language: 'js' })).querySelector('pre');
    expect(pre.dataset.numbers).toBe('true');
    expect(pre.dataset.digits).toBe('1');
    expect(mount(codeBlockHtml({ code: lines(120), language: 'js' })).querySelector('pre').dataset.digits).toBe('3');
    expect(mount(codeBlockHtml({ code: lines(9), language: 'js', numbers: false })).querySelector('pre').dataset.numbers).toBeUndefined();
  });
  it('numbers are CSS-only: the copied text has none', () => {
    const el = mount(codeBlockHtml({ code: lines(8), language: 'js' }));
    expect(el.querySelector('code').textContent).toBe(lines(8));
    expect(el.innerHTML).not.toContain('style=');
  });
  it('long lines get a wrap toggle that flips data-wrap and aria-pressed; short code has none', () => {
    expect(mount(codeBlockHtml({ code: 'short', language: 'js' })).querySelector('.code-block__wrap-button')).toBeNull();
    const el = mount(markdownHtml(`\`\`\`js\n${'x'.repeat(90)}\n\`\`\``));
    const button = el.querySelector('.code-block__wrap-button');
    expect(button.getAttribute('aria-pressed')).toBe('false');
    expect(handleMarkdownEvent({ type: 'click', target: button })).toBe(true);
    expect(el.querySelector('.code-block').dataset.wrap).toBe('true');
    expect(button.getAttribute('aria-pressed')).toBe('true');
    handleMarkdownEvent({ type: 'click', target: button });
    expect(el.querySelector('.code-block').dataset.wrap).toBeUndefined();
  });
  it('never folds long code (a 500-line block is one scrolling block)', () => {
    const el = mount(markdownHtml(`\`\`\`js\n${lines(500)}\n\`\`\``));
    expect(el.querySelectorAll('.line').length).toBe(500);
    expect(el.querySelector('details, [data-folded]')).toBeNull();
  });
});

describe('automatic path chips in plain text', () => {
  it('turns home and absolute paths into chips', () => {
    expect(chips('Open ~/Projekte/OrbitBot/README.md now')).toEqual(['~/Projekte/OrbitBot/README.md']);
    expect(chips('See /Users/me/code/app.rs:42, then')).toEqual(['/Users/me/code/app.rs']);
    expect(chips('Files live in /workspace/repo/src.')).toEqual(['/workspace/repo/src']);
    expect(chips('Config: ~/.config/orbit/settings.json.')).toEqual(['~/.config/orbit/settings.json']);
  });
  it('turns file names with common extensions into chips', () => {
    expect(chips('I changed chat.js and README.md.')).toEqual(['chat.js', 'README.md']);
    expect(chips('crates/server/src/main.rs:12 fails')).toEqual(['crates/server/src/main.rs']);
    expect(chips('(Cargo.toml)')).toEqual(['Cargo.toml']);
  });
  it.each([
    ['URL', 'Read https://example.com/docs/index.html please'],
    ['URL with file', 'https://github.com/a/b/blob/main/src/chat.js'],
    ['version', 'Version 4.2.5 and v1.0 shipped'],
    ['date', 'On 12.03.2026 or 2026-12-07'],
    ['time', 'At 10:30 or 9:05.'],
    ['fraction', 'Half is 1/2 and 3/4'],
    ['and/or', 'this and/or that, w/o it'],
    ['email', 'Mail me@example.com or notes.md@example.com'],
    ['math', 'x/y = 2/3 and a*b/c'],
    ['api route', 'Call /api/chats/12 and /health'],
    ['product name', 'Built with Node.js and Vue.js'],
    ['abbreviation', 'e.g. this, i.e. that, etc.'],
    ['tilde', 'about ~5 minutes, ~10/20'],
    ['domain', 'Visit example.com or www.apple.com/de'],
  ])('does not chip %s', (_, text) => { expect(chips(text)).toEqual([]); });
  it('never chips inside code spans, code blocks or link labels', () => {
    const inline = mount(`<p>${inlineMarkdown('Run `echo chat.js` or `a README.md b`')}</p>`);
    expect(inline.querySelectorAll('[data-slot="markdown-path"]').length).toBe(0);
    expect(inline.querySelectorAll('code').length).toBe(2);
    const block = mount(markdownHtml('```\nopen ~/Projekte/a.md and chat.js\n```'));
    expect(block.querySelectorAll('[data-slot="markdown-path"]').length).toBe(0);
    const link = mount(`<p>${inlineMarkdown('[README.md](https://example.com/readme)')}</p>`);
    expect(link.querySelector('a [data-slot="markdown-path"]')).toBeNull();
    expect(link.querySelector('a').textContent).toBe('README.md');
  });
  it('inline code keeps the chip for plain paths but stays code for commands', () => {
    expect(chips('`~/Projekte/a.md`')).toEqual(['~/Projekte/a.md']);
    expect(chips('`cd ~/Projekte/OrbitBot`')).toEqual([]);
    expect(chips('`npm run lint`')).toEqual([]);
    expect(chips('`cat chat.js | grep x`')).toEqual([]);
    expect(chips('`~/bin/tool --help`')).toEqual([]);
  });
});

describe('commands', () => {
  it('lines starting with "$ " become a shell code block without the prompt', () => {
    const el = mount(markdownHtml('Run:\n\n$ npm run lint\n$ npm run test:unit\n\nDone.'));
    const code = el.querySelector('.code-block');
    expect(code.dataset.language).toBe('sh');
    expect(code.querySelector('code').textContent).toBe('npm run lint\nnpm run test:unit');
    expect(code.querySelector('pre').dataset.numbers).toBeUndefined();
    expect(el.querySelectorAll('p').length).toBe(2);
  });
  it('a dollar amount in a sentence is not a command', () => {
    expect(parseBlocks('It costs $5 today.\nand $ 7 more').every(block => !block.html.includes('code-block'))).toBe(true);
  });
});

describe('wide tables', () => {
  it('sit in a keyboard-focusable scroll wrapper', () => {
    const head = Array.from({ length: 12 }, (_, i) => `Column ${i}`);
    const el = mount(markdownHtml(`| ${head.join(' | ')} |\n|${head.map(() => '---').join('|')}|\n| ${head.map(() => 'a long cell value here').join(' | ')} |`));
    const wrap = el.querySelector('[data-slot="markdown-table"]');
    expect(wrap.tabIndex).toBe(0);
    expect(wrap.querySelectorAll('th').length).toBe(12);
  });
});

describe('the file chip in a narrow bubble', () => {
  it('a file name longer than the bubble ends with three dots instead of being cut, and its line number stays', () => {
    const style = document.createElement('style');
    style.textContent = markdownStyles;
    const box = document.createElement('div');
    box.style.width = '240px';
    box.innerHTML = markdownHtml('`meine_sehr_wichtige_datei_fuer_das_projekt_in_informatik_version_3_final.txt:12`');
    document.body.append(style, box);
    const name = box.querySelector('[data-slot="markdown-path-text"] > b'), around = name.parentElement;
    expect(name.scrollWidth).toBeGreaterThan(name.clientWidth);
    expect(getComputedStyle(name).textOverflow).toBe('ellipsis');
    expect(around.scrollWidth).toBeLessThanOrEqual(around.clientWidth);
    expect(around.querySelector('em').getBoundingClientRect().right).toBeLessThanOrEqual(box.getBoundingClientRect().right);
    style.remove(); box.remove();
  });
});

describe('file names with umlauts', () => {
  it.each(['NFC', 'NFD'])('chips the whole name (%s)', form => {
    const n = text => text.normalize(form);
    expect(chips(n('Ich habe Prüfung.pdf und Hausaufgaben_Größe.md.'))).toEqual([n('Prüfung.pdf'), n('Hausaufgaben_Größe.md')]);
    expect(chips(n('In `Prüfung.pdf` und `Übungen/Lösung.pdf`'))).toEqual([n('Prüfung.pdf'), n('Übungen/Lösung.pdf')]);
    expect(chips(n('Liegt in /Users/x/Schule/Übungen/Lösung.pdf jetzt'))).toEqual([n('/Users/x/Schule/Übungen/Lösung.pdf')]);
  });
  it('still starts a name after another script', () => { expect(chips('请打开README.md')).toEqual(['README.md']); });
});

describe('inline code with a slash', () => {
  it.each(['origin/main', '/compact', '/api/bots', 'km/h', '1/2', 'application/json', '31/12/2026'])('keeps %s whole', code => {
    expect(chips(`\`${code}\``)).toEqual([]);
    expect(mount(`<p>${inlineMarkdown(`\`${code}\``)}</p>`).querySelector('code').textContent).toBe(code);
  });
  it.each(['src/main.rs:12', 'docs/api.md', '~/Projekte/a.md', '~/bin/tool', '/Users/me/x', '/Users/me/Mein Ordner/a.pdf', 'docs/adr/', '/orbitbot/workspace/features/'])('chips %s', code => {
    expect(chips(`\`${code}\``)).toHaveLength(1);
  });
});
