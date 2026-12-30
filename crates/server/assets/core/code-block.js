// HeroUI Pro Code Block (ADR 19), rebuilt as a plain ES module: a surface with an optional header
// (language label + copy button) and a scrolling, syntax-highlighted code region.
// Anatomy (HeroUI): .code-block > .code-block__header (label, .code-block__copy-button) + .code-block__code > pre.shiki.
// HeroUI highlights with Shiki (github-light / github-dark). Shiki is not a dependency here (ADR 3),
// so a small tokenizer below covers the languages the Orbis write; colours are in code-block.css.
import { esc, copyText } from './ui.js';
import { svg } from './icons.js';
import { t } from './i18n.js';
import { pressStates } from './popover.js';

// Gravity UI copy, check and x (MIT), 14 px like HeroUI's copy button.
const icon = (name, slot) => svg(name, 14).replace('<svg ', `<svg data-slot="${slot}" `);

// ------------------------------------------------------------------ highlighting

const LANGUAGE = {
  js: 'js', javascript: 'js', mjs: 'js', cjs: 'js', jsx: 'jsx', ts: 'js', typescript: 'js', tsx: 'jsx', node: 'js',
  json: 'json', jsonc: 'json', json5: 'json',
  rs: 'rust', rust: 'rust', py: 'python', python: 'python', go: 'go', swift: 'c', java: 'c', kotlin: 'c', c: 'c', cpp: 'c', 'c++': 'c', cs: 'c', csharp: 'c', php: 'c',
  sh: 'shell', bash: 'shell', zsh: 'shell', shell: 'shell', console: 'shell', fish: 'shell', powershell: 'shell',
  css: 'css', scss: 'css', less: 'css', html: 'html', xml: 'html', svg: 'html', vue: 'html',
  toml: 'conf', ini: 'conf', yaml: 'conf', yml: 'conf', env: 'conf', dotenv: 'conf', sql: 'sql',
};
const TEXT_NAMES = new Set(['', 'text', 'txt', 'log', 'plaintext', 'plain', 'message', 'mail', 'email']); // words, not code: no colours
const words = list => new Set(list.split(' '));
const KEYWORDS = {
  js: words('as async await break case catch class const continue debugger default delete do else enum export extends finally for from function get if implements import in instanceof interface let new of package private protected public readonly return satisfies set static super switch this throw try type typeof var void while with yield declare abstract keyof infer is namespace'),
  rust: words('as async await break const continue crate dyn else enum extern fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait type unsafe use where while'),
  python: words('and as assert async await break class continue def del elif else except finally for from global if import in is lambda nonlocal not or pass raise return try while with yield'),
  go: words('break case chan const continue default defer else fallthrough for func go goto if import interface map package range return select struct switch type var'),
  c: words('abstract break case catch class const continue default do else enum extends final finally for fun func guard if implements import in interface internal let namespace new override package private protected public return static struct super switch this throw throws try typedef union using val var void volatile while'),
  shell: words('if then else elif fi for while until do done case esac in function return export local readonly unset source alias sudo echo cd'),
  sql: words('select from where and or not insert into values update set delete create table drop alter index join left right inner outer on as group by order having limit offset distinct union all null is in like primary key references default'),
};
const CONSTANTS = words('true false null undefined NaN Infinity None True False nil void any string number boolean never unknown object symbol bigint i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 usize isize bool str char int float double long');
const SLASH_COMMENT = new Set(['js', 'jsx', 'json', 'rust', 'go', 'c', 'css']);
const HASH_COMMENT = new Set(['python', 'shell', 'conf']);

/** Tokens [kind, text] for `code`. Kinds: k keyword, s string, c comment, n constant/number/type, f function, v variable/parameter, t tag, a attribute, p punctuation, '' plain. */
export function tokenize(code, language = 'plaintext') {
  const lang = LANGUAGE[String(language).toLowerCase()] || (TEXT_NAMES.has(String(language).toLowerCase()) ? 'plain' : 'c');
  const out = [];
  if (lang === 'plain') return [['', code]];
  const keywords = KEYWORDS[lang === 'jsx' ? 'js' : lang] || new Set();
  const push = (kind, text) => { const last = out[out.length - 1]; if (last && last[0] === kind) last[1] += text; else out.push([kind, text]); };
  const significant = () => { for (let k = out.length - 1; k >= 0; k--) if (out[k][1].trim()) return out[k]; return null; };
  let i = 0, depth = 0;
  const rest = () => code.slice(i);
  const take = regex => { const match = regex.exec(rest()); return match ? match[0] : ''; };
  while (i < code.length) {
    const ch = code[i], two = code.slice(i, i + 2);
    let m;
    // comments
    if (SLASH_COMMENT.has(lang) && two === '//' && lang !== 'css') { m = take(/^\/\/[^\n]*/); push('c', m); i += m.length; continue; }
    if ((SLASH_COMMENT.has(lang)) && two === '/*') { const end = code.indexOf('*/', i + 2); m = code.slice(i, end < 0 ? code.length : end + 2); push('c', m); i += m.length; continue; }
    if (HASH_COMMENT.has(lang) && ch === '#' && (lang !== 'shell' || !/\S/.test(code[i - 1] || ' ') || code[i - 1] === '\n')) { m = take(/^#[^\n]*/); push('c', m); i += m.length; continue; }
    if (lang === 'sql' && two === '--') { m = take(/^--[^\n]*/); push('c', m); i += m.length; continue; }
    if (lang === 'html' && code.startsWith('<!--', i)) { const end = code.indexOf('-->', i + 4); m = code.slice(i, end < 0 ? code.length : end + 3); push('c', m); i += m.length; continue; }
    // markup tags (html, jsx)
    if ((lang === 'html' || lang === 'jsx') && ch === '<' && /^<\/?[A-Za-z]/.test(rest())) {
      const before = significant();
      if (lang === 'html' || !before || !/^[\w)\]"'`]$/.test(before[1].slice(-1)) || /^(return|=>|\(|,|\{|\?|:|&&|\|\|)$/.test(before[1].trim())) {
        m = take(/^<\/?/); push('p', m); i += m.length;
        m = take(/^[\w.:-]+/); push(/^[A-Z]/.test(m) || m.includes('.') ? 'n' : 't', m); i += m.length;
        while (i < code.length && !/^\/?>/.test(rest())) {
          if (/^\s/.test(code[i])) { m = take(/^\s+/); push('', m); i += m.length; continue; }
          if (code[i] === '"' || code[i] === "'") { const q = code[i]; const end = code.indexOf(q, i + 1); m = code.slice(i, end < 0 ? code.length : end + 1); push('s', m); i += m.length; continue; }
          if (code[i] === '{') { let level = 0, j = i; for (; j < code.length; j++) { if (code[j] === '{') level++; else if (code[j] === '}' && --level === 0) break; } push('p', '{'); for (const token of tokenize(code.slice(i + 1, j), language)) push(...token); if (j < code.length) push('p', '}'); i = j + 1; continue; }
          if (code[i] === '=') { push('k', '='); i++; continue; }
          m = take(/^[\w.:@-]+/); if (m) { push('a', m); i += m.length; continue; }
          push('p', code[i]); i++;
        }
        m = take(/^\/?>/); if (m) { push('p', m); i += m.length; }
        continue;
      }
    }
    // strings
    if (ch === '"' || ch === "'" || (ch === '`' && lang !== 'shell' && lang !== 'conf')) {
      if (ch === "'" && lang === 'rust' && /^'[A-Za-z_]\w*(?!')/.test(rest()) && !/^'.'/.test(rest())) { m = take(/^'[A-Za-z_]\w*/); push('k', m); i += m.length; continue; }
      let j = i + 1, text = ch;
      if (ch === '`' && (lang === 'js' || lang === 'jsx')) {
        push('s', '`');
        while (j < code.length && code[j] !== '`') {
          if (code[j] === '\\') { push('s', code.slice(j, j + 2)); j += 2; continue; }
          if (code[j] === '$' && code[j + 1] === '{') {
            let level = 0, k = j + 1;
            for (; k < code.length; k++) { if (code[k] === '{') level++; else if (code[k] === '}' && --level === 0) break; }
            push('n', '${'); for (const token of tokenize(code.slice(j + 2, k), language)) push(...token); if (k < code.length) push('n', '}');
            j = k + 1; continue;
          }
          push('s', code[j]); j++;
        }
        if (j < code.length) push('s', '`');
        i = j + 1; continue;
      }
      while (j < code.length && code[j] !== ch && !(code[j] === '\n' && ch !== '`' && lang !== 'python')) { if (code[j] === '\\') j++; j++; }
      text = code.slice(i, Math.min(code.length, j + 1));
      push(lang === 'json' && /^\s*:/.test(code.slice(j + 1)) ? 'n' : 's', text); i += text.length; continue;
    }
    // numbers
    if (/[0-9]/.test(ch) && !/[\w$]/.test(code[i - 1] || '')) { m = take(/^(0x[\da-f_]+|0b[01_]+|\d[\d_]*(\.\d+)?(e[+-]?\d+)?)[a-z\d]*/i); push('n', m); i += m.length; continue; }
    // css: selectors, properties, at-rules
    if (lang === 'css') {
      if (ch === '@') { m = take(/^@[\w-]+/); push('k', m); i += m.length; continue; }
      if (/[\w-]/.test(ch)) {
        m = take(/^[\w-]+/);
        const after = code.slice(i + m.length);
        const inBlock = (code.slice(0, i).match(/\{/g) || []).length > (code.slice(0, i).match(/\}/g) || []).length;
        push(inBlock ? (/^\s*:/.test(after) ? 'n' : /^\s*\(/.test(after) ? 'f' : '') : 't', m); i += m.length; continue;
      }
    }
    // shell variables and flags
    if (lang === 'shell' && ch === '$') { m = take(/^\$(\{[^}]*\}|\w+|.)/); push('v', m); i += m.length; continue; }
    if (lang === 'shell' && ch === '-' && /\s/.test(code[i - 1] || '\n')) { m = take(/^--?[\w-]+/); if (m) { push('n', m); i += m.length; continue; } }
    // identifiers
    if (/[A-Za-z_$]/.test(ch)) {
      m = take(/^[A-Za-z_$][\w$]*!?/);
      const word = m.replace(/!$/, ''), after = code.slice(i + m.length), prev = code[i - 1] || '';
      let kind = '';
      if (lang === 'conf') kind = /^\s*[=:]/.test(after) && /(^|\n)\s*$/.test(code.slice(0, i)) ? 't' : CONSTANTS.has(word) ? 'n' : '';
      else if (lang === 'sql') kind = KEYWORDS.sql.has(word.toLowerCase()) ? 'k' : '';
      else if (keywords.has(word) && prev !== '.') kind = 'k';
      else if (CONSTANTS.has(word)) kind = 'n';
      else if (m.endsWith('!') && lang === 'rust') kind = 'f';
      else if (/^\s*(<[^>()]*>)?\s*\(/.test(after) && lang !== 'shell') kind = 'f';
      else if (lang === 'shell' && /(^|\n|[;|&]\s*)\s*$/.test(code.slice(0, i))) kind = 'f';
      else if (/^[A-Z]/.test(word) && lang !== 'shell') kind = 'n';
      else if ((lang === 'js' || lang === 'jsx') && depth > 0 && /^\??\s*:/.test(after)) kind = 'v';
      else if (lang === 'python' && /^\s*=(?!=)/.test(after) && depth > 0) kind = 'v';
      else if (lang === 'json') kind = 'n';
      push(kind, m); i += m.length; continue;
    }
    if (ch === '(') depth++;
    else if (ch === ')') depth = Math.max(0, depth - 1);
    if (/[=+\-*/%<>!&|^~?:]/.test(ch) && lang !== 'json' && lang !== 'conf' && lang !== 'css') { m = take(/^(=>|[=+\-*/%<>!&|^~?:]+)/); push(m === ':' || m === '?' ? '' : 'k', m); i += m.length; continue; }
    push('', ch); i++;
  }
  return out;
}

// A unified diff: the language says so, or an unlabeled block has hunk headers / "diff --git" / a ---/+++ pair.
const DIFF_NAMES = new Set(['diff', 'patch', 'udiff']);
export function isDiff(code, language = '') {
  const lang = String(language || '').toLowerCase();
  if (DIFF_NAMES.has(lang)) return true;
  if (lang && lang !== 'plaintext' && lang !== 'text' && lang !== 'txt') return false;
  return /^@@ -\d+(?:,\d+)? \+\d+(?:,\d+)? @@/m.test(code) || /^diff --git /m.test(code) || /^--- \S.*\n\+\+\+ \S/m.test(code);
}
const diffKind = line => /^(?:\+\+\+ |--- |diff |index |new file|deleted file|similarity |rename )/.test(line) ? 'meta'
  : line.startsWith('@@') ? 'hunk' : line.startsWith('+') ? 'add' : line.startsWith('-') ? 'del' : '';

// Drawings and columns stand on their spaces: box lines, a tab or a gap of three spaces inside a line, "+---+".
const ALIGNED = /[\u2500-\u259F]|\S(?:\t| {3,})\S|\+-{2,}|-{2,}\+/;
// Code without a language: a line that ends like a statement or a block, a tag, or a start only code has.
const CODE_LINE = /[{};]\s*$|^\s*(?:[{}[\]]|<[a-z!/]|\/\/|#!|\$ |(?:const|let|var)\s+\w+\s*=|(?:import|from)\s+\S+\s*$|(?:def|fn|function)\s+\w+\s*\(|SELECT\s|(?:sudo|npm|npx|git|curl|pip|python3?|brew|docker)\s\S)/m;
/** Is this block words to copy (a message, a list, an address) and not code? It wraps then instead of running out of the bubble. */
export const isText = (code, language = '') => TEXT_NAMES.has(String(language || '').toLowerCase()) && !isDiff(code, language) && !ALIGNED.test(code) && (!!language || !CODE_LINE.test(code));

/** Lines of code that get line numbers (more than this). */
export const NUMBERS_OVER = 5;
const LONG_LINE = 60;

/** Highlighted HTML for `code`: one <span class="line"> per line, token spans inside (escaped). A diff colours +/- lines instead of tokens. */
export function highlight(code, language) {
  code = String(code ?? '');
  if (isDiff(code, language)) {
    return code.split('\n').map(line => { const kind = diffKind(line); return `<span class="line${kind ? ` line--${kind}` : ''}">${esc(line)}</span>`; }).join('\n');
  }
  const lines = [[]];
  for (const [kind, text] of tokenize(code, language)) {
    text.split('\n').forEach((part, index) => {
      if (index) lines.push([]);
      if (part) lines[lines.length - 1].push(kind ? `<span class="tok-${kind}">${esc(part)}</span>` : esc(part));
    });
  }
  return lines.map(parts => `<span class="line">${parts.join('')}</span>`).join('\n');
}

// ------------------------------------------------------------------ markup

const copyLabel = () => t('Code kopieren', 'Copy code');
const wrapLabel = () => t('Zeilenumbruch', 'Wrap lines');

/** The copy button: HeroUI ghost icon button, sm, 24 px, with copy / check icons that cross-fade. */
export const copyButtonHtml = ({ label = copyLabel() } = {}) =>
  `<button type="button" class="button button--icon-only button--sm button--ghost code-block__copy-button" data-slot="code-block-copy-button" aria-label="${esc(label)}" title="${esc(label)}"><span class="pressable-feedback__highlight" aria-hidden="true"></span><span class="code-block__copy-button-icon-motion" data-slot="code-block-copy-button-icon-motion">${icon('copy', 'copy-icon')}${icon('check', 'check-icon')}${icon('x', 'fail-icon')}</span></button>`;

/** Wrap toggle (a quiet text button): long code scrolls sideways by default; a press wraps it. */
const wrapButtonHtml = () => `<button type="button" class="button button--sm button--ghost code-block__wrap-button" data-slot="code-block-wrap-button" aria-pressed="false" title="${esc(wrapLabel())}">${esc(t('Umbruch', 'Wrap'))}</button>`;

/**
 * The code block as an HTML string. code, language (label + highlighting; '' → plain), header
 * (false hides the whole row), copy (false hides the button), label (header text; defaults to the
 * language), labelClass (extra class of the label: 'markdown__code-language' in Markdown),
 * numbers (line numbers; default: more than NUMBERS_OVER lines). Diffs (also unlabeled ones) get +/- colouring.
 * Code is never folded: it scrolls sideways, and the wrap toggle shows up for long lines. prose: words to copy (isText), wrapped, without numbers.
 */
export function codeBlockHtml({ code = '', language = '', header = true, copy = true, label, labelClass = '', numbers, prose = false } = {}) {
  // header: false keeps the copy button: it floats in the top right corner and shows on hover or focus.
  code = String(code ?? '');
  const diff = isDiff(code, language);
  if (diff && !language) language = 'diff';
  const text = label ?? language, rows = code.split('\n').length;
  const numbered = numbers ?? (!prose && rows > NUMBERS_OVER);
  const wrappable = !prose && (header || copy) && code.split('\n').some(line => line.length > LONG_LINE);
  const head = header && (text || copy)
    ? `<div class="code-block__header" data-slot="code-block-header"><span data-slot="code-block-language"${labelClass ? ` class="${esc(labelClass)}"` : ''}>${esc(text || '')}</span>${wrappable || copy ? `<span class="code-block__tools">${wrappable ? wrapButtonHtml() : ''}${copy ? copyButtonHtml() : ''}</span>` : ''}</div>` : '';
  const floating = !header && copy ? `<span class="code-block__tools code-block__tools--floating" data-slot="code-block-tools">${wrappable ? wrapButtonHtml() : ''}${copyButtonHtml()}</span>` : '';
  const attrs = `${numbered ? ` data-numbers="true" data-digits="${Math.min(4, String(rows).length)}"` : ''}${diff ? ' data-diff="true"' : ''}`;
  return `<div class="code-block${prose ? ' code-block--text' : ''}" data-slot="code-block"${prose ? ' data-wrap="true"' : ''}${language ? ` data-language="${esc(language)}"` : ''}>${head}<div class="code-block__code" data-slot="code-block-code"><pre class="shiki" tabindex="0"${attrs}><code>${highlight(code, language)}</code></pre></div>${floating}</div>`;
}

// ------------------------------------------------------------------ behaviour

const RESET_MS = 2000;
/** Copies the block's code and swaps the icon to a check (or an x when copying failed) for 2 s. */
export async function copyFromButton(button, onCopy) {
  const block = button.closest('.code-block');
  const code = block?._code ?? block?.querySelector('.code-block__code code')?.textContent ?? '';
  const ok = await copyText(code);
  clearTimeout(button._reset);
  button.dataset.copied = ok ? 'true' : 'false';
  const label = ok ? t('Kopiert', 'Copied') : t('Nicht kopiert', 'Not copied');
  button.setAttribute('aria-label', label); button.title = label;
  button._reset = setTimeout(() => { delete button.dataset.copied; button.setAttribute('aria-label', copyLabel()); button.title = copyLabel(); }, RESET_MS);
  onCopy?.(code, ok);
  return ok;
}

/** For a delegated click handler (markup from codeBlockHtml): true when the click hit a copy button or the wrap toggle. */
export function handleCodeBlockClick(event, onCopy) {
  const wrap = event.target.closest?.('.code-block__wrap-button');
  if (wrap) {
    const block = wrap.closest('.code-block'), on = block.dataset.wrap !== 'true';
    if (on) block.dataset.wrap = 'true'; else delete block.dataset.wrap;
    wrap.setAttribute('aria-pressed', String(on));
    return true;
  }
  const button = event.target.closest?.('.code-block__copy-button');
  if (!button || button.disabled) return false;
  copyFromButton(button, onCopy);
  return true;
}

/** One click listener on `root` for every code block inside (also the ones added later). Returns a cleanup. */
export function bindCodeBlocks(root, { onCopy } = {}) {
  const onClick = event => handleCodeBlockClick(event, onCopy);
  root.addEventListener('click', onClick);
  return () => root.removeEventListener('click', onClick);
}

/**
 * A live code block. Options as codeBlockHtml plus onCopy(code, ok).
 * Returns { el, setCode(code, language?), destroy }.
 */
export function createCodeBlock(options = {}) {
  const holder = document.createElement('div');
  holder.innerHTML = codeBlockHtml(options);
  const el = holder.firstElementChild;
  let language = options.language || '';
  el._code = String(options.code ?? '');
  const button = el.querySelector('.code-block__copy-button');
  const cleanups = [];
  if (button) {
    cleanups.push(pressStates(button));
    const onClick = () => copyFromButton(button, options.onCopy);
    button.addEventListener('click', onClick);
    cleanups.push(() => button.removeEventListener('click', onClick));
  }
  return {
    el,
    setCode(code, nextLanguage = language) {
      language = nextLanguage;
      el._code = String(code ?? '');
      const pre = el.querySelector('pre'), rows = el._code.split('\n').length;
      pre.querySelector('code').innerHTML = highlight(el._code, language);
      pre.toggleAttribute('data-numbers', options.numbers ?? rows > NUMBERS_OVER); pre.dataset.digits = Math.min(4, String(rows).length);
      pre.toggleAttribute('data-diff', isDiff(el._code, language));
      if (language) el.dataset.language = language; else delete el.dataset.language;
    },
    destroy() { cleanups.forEach(fn => fn()); clearTimeout(button?._reset); el.remove(); },
  };
}
