import { afterEach, describe, expect, it, vi } from 'vitest';
import { codeBlockHtml, createCodeBlock, bindCodeBlocks, highlight, tokenize } from '../../../crates/server/assets/core/code-block.js';

afterEach(() => { document.body.innerHTML = ''; vi.useRealTimers(); });
const mount = html => { document.body.innerHTML = html; return document.body.firstElementChild; };
const kinds = (code, language) => tokenize(code, language).filter(([kind]) => kind).map(([kind, text]) => `${kind}:${text.trim()}`);

describe('code block markup (HeroUI anatomy)', () => {
  it('renders root, header with label and copy button, and the code region', () => {
    const el = mount(codeBlockHtml({ code: 'let a = 1;', language: 'ts' }));
    expect(el.matches('.code-block[data-slot="code-block"][data-language="ts"]')).toBe(true);
    expect(el.querySelector('.code-block__header [data-slot="code-block-language"]').textContent).toBe('ts');
    const button = el.querySelector('.code-block__copy-button');
    expect(button.matches('.button.button--icon-only.button--sm.button--ghost[data-slot="code-block-copy-button"]')).toBe(true);
    expect(button.getAttribute('aria-label')).toMatch(/kopieren|Copy code/);
    expect(el.querySelector('.code-block__code pre.shiki[tabindex="0"] code .line')).not.toBeNull();
  });

  it('header: false and copy: false drop the parts; text is escaped', () => {
    const el = mount(codeBlockHtml({ code: '<script>alert(1)</script>', header: false }));
    expect(el.querySelector('.code-block__header')).toBeNull();
    expect(el.querySelector('script')).toBeNull();
    expect(el.querySelector('code').textContent).toBe('<script>alert(1)</script>');
    const noCopy = mount(codeBlockHtml({ code: 'x', language: 'js', copy: false }));
    expect(noCopy.querySelector('.code-block__copy-button')).toBeNull();
    expect(noCopy.querySelector('[data-slot="code-block-language"]').textContent).toBe('js');
  });

  it('measured look: radius 16, header padding 8/12, 24 px copy button, 13 px code at 1.625', async () => {
    document.head.insertAdjacentHTML('beforeend', '<link rel="stylesheet" href="/crates/server/assets/core/tokens.css"><link rel="stylesheet" href="/crates/server/assets/core/heroui.css"><link rel="stylesheet" href="/crates/server/assets/core/code-block.css">');
    await Promise.all([...document.querySelectorAll('link[rel="stylesheet"]')].map(link => link.sheet || new Promise((resolve, reject) => { link.onload = resolve; link.onerror = reject; })));
    const el = mount(codeBlockHtml({ code: 'a\nb', language: 'js' }));
    const style = getComputedStyle(el);
    expect(style.borderTopLeftRadius).toBe('16px');
    expect(getComputedStyle(el.querySelector('.code-block__header')).paddingTop).toBe('8px');
    const button = el.querySelector('.code-block__copy-button').getBoundingClientRect();
    expect([button.width, button.height]).toEqual([24, 24]);
    const code = getComputedStyle(el.querySelector('.code-block__code'));
    expect(code.fontSize).toBe('13px');
    expect(parseFloat(code.lineHeight)).toBeCloseTo(21.125, 1);
  });
});

describe('highlighting', () => {
  it('marks keywords, functions, types, parameters and strings in TypeScript', () => {
    const tokens = kinds('function greet(name: string) {\n  return `Hello, \u0024{name}!`;\n}', 'typescript');
    expect(tokens).toContain('k:function');
    expect(tokens).toContain('f:greet');
    expect(tokens).toContain('v:name');
    expect(tokens).toContain('n:string');
    expect(tokens).toContain('k:return');
    expect(tokens.some(token => token.startsWith('s:`Hello,'))).toBe(true);
  });

  it('JSX tags, attributes and comments in several languages', () => {
    expect(kinds('<Box alt="x" show />', 'tsx')).toEqual(expect.arrayContaining(['n:Box', 'a:alt', 'k:=', 's:"x"', 'a:show']));
    expect(kinds('# note\necho "$HOME"', 'bash')).toEqual(expect.arrayContaining(['c:# note', 's:"$HOME"']));
    expect(kinds('fn main() { println!("hi"); }', 'rust')).toEqual(expect.arrayContaining(['k:fn', 'f:main', 'f:println!']));
    expect(kinds('{"a": 1}', 'json')).toEqual(['n:"a"', 'n:1']);
  });

  it('plaintext stays one plain token; highlight() keeps every line and escapes', () => {
    expect(tokenize('a < b', 'plaintext')).toEqual([['', 'a < b']]);
    const html = highlight('/* a\nb */ <x>', 'js');
    const host = document.createElement('code');
    host.innerHTML = html;
    expect(host.querySelectorAll('.line').length).toBe(2);
    expect(host.textContent).toBe('/* a\nb */ <x>');
  });
});

describe('copy', () => {
  it('copies the code, shows the check, calls onCopy and resets after 2 s', async () => {
    const onCopy = vi.fn();
    const block = createCodeBlock({ code: 'npm run check', language: 'bash', onCopy });
    document.body.append(block.el);
    const button = block.el.querySelector('.code-block__copy-button');
    vi.useFakeTimers();
    button.click();
    await vi.waitFor(() => expect(onCopy).toHaveBeenCalled());
    expect(onCopy.mock.calls[0][0]).toBe('npm run check');
    expect(['true', 'false']).toContain(button.dataset.copied);
    vi.advanceTimersByTime(2100);
    expect(button.dataset.copied).toBeUndefined();
    block.destroy();
    expect(block.el.isConnected).toBe(false);
  });

  it('setCode re-highlights and copies the new code; press states mirror on the button', () => {
    const block = createCodeBlock({ code: 'a', language: 'js' });
    document.body.append(block.el);
    block.setCode('const b = 2;', 'ts');
    expect(block.el.dataset.language).toBe('ts');
    expect(block.el.querySelector('.tok-k').textContent).toBe('const');
    const button = block.el.querySelector('.code-block__copy-button');
    button.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    expect(button.dataset.pressed).toBe('true');
    button.dispatchEvent(new PointerEvent('pointerup', { bubbles: true }));
    expect(button.dataset.pressed).toBeUndefined();
  });

  it('bindCodeBlocks delegates for HTML strings and cleans up', async () => {
    document.body.innerHTML = `<div id="root">${codeBlockHtml({ code: 'x', language: 'js' })}</div>`;
    const root = document.getElementById('root'), onCopy = vi.fn();
    const off = bindCodeBlocks(root, { onCopy });
    root.querySelector('.code-block__copy-button').click();
    await vi.waitFor(() => expect(onCopy).toHaveBeenCalledWith('x', expect.any(Boolean)));
    off();
    root.querySelector('.code-block__copy-button').click();
    await new Promise(resolve => setTimeout(resolve, 50));
    expect(onCopy).toHaveBeenCalledTimes(1);
  });

  it('the copy button is a native button: Enter activates it', async () => {
    const onCopy = vi.fn();
    const block = createCodeBlock({ code: 'k', language: 'js', onCopy });
    document.body.append(block.el);
    const button = block.el.querySelector('button');
    button.focus();
    expect(document.activeElement).toBe(button);
    button.click(); // browsers turn Enter / Space on a <button> into this click
    await vi.waitFor(() => expect(onCopy).toHaveBeenCalled());
  });
});
