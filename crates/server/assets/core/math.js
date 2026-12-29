// Formulas: a small TeX subset turned into MathML, which every browser (also WebKit in the Mac app)
// draws natively, so no math library is needed (ADR 3). Covers what chat answers use: powers and indices, \frac,
// \sqrt, Greek letters, \text, operators and relations, \sum / \int with limits, \left( … \right), spacing.
// Unknown commands stay readable as text. Every piece of text is escaped; only the tags below are written.
import { esc } from './ui.js';

// Greek letters and a few symbols by name (a name list beside the characters, in the same order).
const SYMBOL_NAMES = 'alpha beta gamma delta epsilon varepsilon zeta eta theta vartheta iota kappa lambda mu nu xi pi varpi rho varrho sigma varsigma tau upsilon phi varphi chi psi omega Gamma Delta Theta Lambda Xi Pi Sigma Upsilon Phi Psi Omega infty partial nabla hbar ell emptyset varnothing';
const SYMBOL_CHARS = 'αβγδϵεζηθϑικλμνξπϖρϱσςτυϕφχψωΓΔΘΛΞΠΣΥΦΨΩ∞∂∇ℏℓ∅∅';
const GREEK = Object.fromEntries(SYMBOL_NAMES.split(' ').map((name, k) => [name, [...SYMBOL_CHARS][k]]));
const OPERATORS = {
  cdot: '⋅', times: '×', div: '÷', pm: '±', mp: '∓', ast: '∗', star: '⋆', circ: '∘', bullet: '∙',
  leq: '≤', le: '≤', geq: '≥', ge: '≥', neq: '≠', ne: '≠', approx: '≈', sim: '∼', simeq: '≃', cong: '≅', equiv: '≡', propto: '∝',
  ll: '≪', gg: '≫', to: '→', rightarrow: '→', leftarrow: '←', leftrightarrow: '↔', Rightarrow: '⇒', Leftarrow: '⇐',
  Leftrightarrow: '⇔', implies: '⟹', iff: '⟺', mapsto: '↦', in: '∈', notin: '∉', ni: '∋', subset: '⊂', subseteq: '⊆',
  supset: '⊃', supseteq: '⊇', cup: '∪', cap: '∩', setminus: '∖', land: '∧', wedge: '∧', lor: '∨', vee: '∨', neg: '¬', lnot: '¬',
  forall: '∀', exists: '∃', perp: '⊥', parallel: '∥', mid: '∣', angle: '∠', degree: '°',
  ldots: '…', dots: '…', cdots: '⋯', vdots: '⋮', ddots: '⋱', prime: '′',
  langle: '⟨', rangle: '⟩', lceil: '⌈', rceil: '⌉', lfloor: '⌊', rfloor: '⌋', vert: '|', Vert: '‖', lbrace: '{', rbrace: '}',
};
// Big operators: limits go under and over in a block formula, to the side in a sentence (as in TeX).
const LARGE = { sum: '∑', prod: '∏', coprod: '∐', int: '∫', iint: '∬', iiint: '∭', oint: '∮', bigcup: '⋃', bigcap: '⋂' };
// Function names written upright; the ones with limits put them under the name in a block formula.
const FUNCTIONS = new Set(['sin', 'cos', 'tan', 'cot', 'sec', 'csc', 'arcsin', 'arccos', 'arctan', 'sinh', 'cosh', 'tanh', 'log', 'ln', 'lg', 'exp', 'det', 'dim', 'ker', 'deg', 'arg', 'gcd', 'Pr']);
const LIMIT_FUNCTIONS = new Set(['lim', 'max', 'min', 'sup', 'inf', 'limsup', 'liminf']);
const SPACES = { ',': '0.1667em', ':': '0.2222em', '>': '0.2222em', ';': '0.2778em', ' ': '0.25em', quad: '1em', qquad: '2em', enspace: '0.5em', thinspace: '0.1667em' };
const ACCENTS = { hat: '^', widehat: '^', bar: '¯', overline: '¯', vec: '→', tilde: '~', widetilde: '~', dot: '˙', ddot: '¨' };
const FONTS = { mathrm: 'normal', mathbf: 'bold', mathit: 'italic', mathsf: 'sans-serif', mathtt: 'monospace', mathcal: 'script', mathbb: 'double-struck', operatorname: 'normal', textbf: 'bold', textit: 'italic', boldsymbol: 'bold' };
const TEXT = new Set(['text', 'textrm', 'textup', 'mbox', 'textnormal']);
const OPEN = '([{⟨⌈⌊|‖', CLOSE = ')]}⟩⌉⌋|‖';
const MAX_DEPTH = 40;
// Where a \left group ends: its \right (not \rightarrow), or the end of the group or cell around it when \right is missing.
const CLOSING = /^\\right(?![A-Za-z])/;
const FENCE_END = /^(?:\\right(?![A-Za-z])|\\end(?![A-Za-z])|[}&])/;

const mo = (text, attrs = '') => `<mo${attrs}>${esc(text)}</mo>`;
const row = parts => parts.length === 1 ? parts[0] : `<mrow>${parts.join('')}</mrow>`;

// Bold, double-struck and script letters as their Unicode math characters: MathML Core (Chromium) draws mathvariant only as "normal".
const ALPHABETS = {
  bold: { upper: 0x1D400, lower: 0x1D41A, digit: 0x1D7CE },
  'double-struck': { upper: 0x1D538, lower: 0x1D552, digit: 0x1D7D8, holes: { C: 'ℂ', H: 'ℍ', N: 'ℕ', P: 'ℙ', Q: 'ℚ', R: 'ℝ', Z: 'ℤ' } },
  script: { upper: 0x1D49C, lower: 0x1D4B6, holes: { B: 'ℬ', E: 'ℰ', F: 'ℱ', H: 'ℋ', I: 'ℐ', L: 'ℒ', M: 'ℳ', R: 'ℛ', e: 'ℯ', g: 'ℊ', o: 'ℴ' } },
};
const restyle = (text, variant) => {
  const alphabet = ALPHABETS[variant];
  return [...text].map(char => {
    if (alphabet.holes?.[char]) return alphabet.holes[char];
    if (/[A-Z]/.test(char)) return String.fromCodePoint(alphabet.upper + char.charCodeAt(0) - 65);
    if (/[a-z]/.test(char)) return String.fromCodePoint(alphabet.lower + char.charCodeAt(0) - 97);
    if (/\d/.test(char) && alphabet.digit) return String.fromCodePoint(alphabet.digit + char.charCodeAt(0) - 48);
    return char;
  }).join('');
};
/** The letters of a converted formula in a font: upright (normal, sans, mono), or as Unicode math letters (bold, double-struck, script). */
const fontOf = (body, variant) => ALPHABETS[variant]
  ? body.replace(/<(mi|mn)( mathvariant="normal")?>([^<]*)<\/\1>/g, (_, _tag, _normal, text) => `<mi mathvariant="normal">${restyle(text, variant)}</mi>`)
  : variant === 'italic' ? body : body.replace(/<mi>/g, '<mi mathvariant="normal">');

/** A TeX formula as MathML markup (<math …>). display: a block formula on its own line. Never throws. */
export function texToMathml(tex, display = false) {
  const source = String(tex ?? '');
  let body;
  try { body = convert(source, display); } catch { body = `<mtext>${esc(source)}</mtext>`; }
  return `<math xmlns="http://www.w3.org/1998/Math/MathML" class="markdown__math" data-slot="markdown-math"${display ? ' display="block"' : ''}><semantics>${body}<annotation encoding="application/x-tex">${esc(source)}</annotation></semantics></math>`;
}

function convert(source, display) {
  let i = 0, depth = 0;
  const peek = () => source[i];
  const skipSpace = () => { while (i < source.length && /\s/.test(source[i])) i++; };
  const command = () => {
    // source[i] is "\"; a letter run or one other character
    const match = /^\\([A-Za-z]+|.)/s.exec(source.slice(i));
    if (!match) { i++; return '\\'; }
    i += match[0].length;
    return match[1];
  };
  // A {…} group as raw text (for \text, \begin names, \sqrt[n]).
  const rawGroup = (open = '{', close = '}') => {
    skipSpace();
    if (source[i] !== open) return null;
    let level = 0;
    const start = i + 1;
    for (; i < source.length; i++) {
      if (source[i] === '\\') { i++; continue; }
      if (source[i] === open) level++;
      else if (source[i] === close && --level === 0) { i++; return source.slice(start, i - 1); }
    }
    return source.slice(start);
  };
  // One argument: a {group} or a single token.
  const argument = () => {
    skipSpace();
    if (source[i] === '{') { i++; const inner = sequence('}'); if (source[i] === '}') i++; return row(inner.length ? inner : ['<mrow></mrow>']); }
    return atom() || '<mrow></mrow>';
  };
  const delimiter = () => {
    skipSpace();
    if (source[i] === '\\') {
      const name = command();
      if (name === '{' || name === '}') return name;
      if (name === '|') return '‖';
      return OPERATORS[name] || '';
    }
    const char = source[i++] || '';
    return char === '.' ? '' : char;
  };
  // One atom without scripts.
  function atom() {
    skipSpace();
    const char = peek();
    if (char === undefined || char === '}' || char === '&') return null;
    if (char === '{') { i++; const inner = sequence('}'); if (source[i] === '}') i++; return row(inner.length ? inner : ['<mrow></mrow>']); }
    if (/\d/.test(char) || (char === '.' && /\d/.test(source[i + 1] || ''))) {
      // 123,45 and 3.14 are one number; "1, 2" (comma and space) stays a list.
      // "123{,}45" is TeX's way to write a decimal comma without space.
      const match = /^\d*(?:(?:[.,]|\{,\})\d+)*/.exec(source.slice(i)) || ['', ''];
      const number = match[0] || char;
      i += number.length;
      return `<mn>${esc(number.replace(/\{,\}/g, ','))}</mn>`;
    }
    if (/\p{L}/u.test(char)) { i++; return `<mi>${esc(char)}</mi>`; }
    // € 5 and 50 % read as symbols next to the number, not as operators with space around them.
    if (/[\p{Sc}%°]/u.test(char)) { i++; return `<mi mathvariant="normal">${esc(char)}</mi>`; }
    if (char === '\\') {
      const name = command();
      if (name === '\\') return '<mspace linebreak="newline"></mspace>';
      if (SPACES[name]) return `<mspace width="${SPACES[name]}"></mspace>`;
      if (name === '!') return '';
      if (name === '%' || name === '$') return `<mi mathvariant="normal">${esc(name)}</mi>`;
      if (name === '{' || name === '}' || name === '#' || name === '&' || name === '_') return mo(name);
      if (GREEK[name]) return /^[A-Z]/.test(name) ? `<mi mathvariant="normal">${GREEK[name]}</mi>` : `<mi>${GREEK[name]}</mi>`;
      if (OPERATORS[name]) return mo(OPERATORS[name]);
      if (LARGE[name]) return mo(LARGE[name], display ? ' largeop="true"' : '');
      if (FUNCTIONS.has(name) || LIMIT_FUNCTIONS.has(name)) return `<mi>${name}</mi>`;
      if (name === 'frac' || name === 'dfrac' || name === 'tfrac' || name === 'cfrac') { const top = argument(), bottom = argument(); return `<mfrac>${top}${bottom}</mfrac>`; }
      if (name === 'binom') { const top = argument(), bottom = argument(); return `<mrow>${mo('(')}<mfrac linethickness="0">${top}${bottom}</mfrac>${mo(')')}</mrow>`; }
      if (name === 'sqrt') {
        const index = rawGroup('[', ']');
        const body = argument();
        return index !== null ? `<mroot>${body}${convert(index, false)}</mroot>` : `<msqrt>${body}</msqrt>`;
      }
      if (TEXT.has(name)) { const text = rawGroup(); return `<mtext>${esc((text ?? '').replace(/\\([{}$%&#_])/g, '$1').replace(/^ | $/g, '\u00a0'))}</mtext>`; }
      if (FONTS[name]) return fontOf(argument(), FONTS[name]);
      if (ACCENTS[name]) { const body = argument(); return `<mover accent="true">${body}${mo(ACCENTS[name])}</mover>`; }
      if (name === 'underline') { const body = argument(); return `<munder accentunder="true">${body}${mo('_')}</munder>`; }
      if (name === 'left') {
        // The whole bracket is one group: a power after \right belongs to all of it, and both marks grow with what stands between.
        const fence = delim => delim ? [mo(delim, ' stretchy="true"')] : [];
        const open = fence(delimiter()), inner = sequence(FENCE_END);
        const close = CLOSING.test(source.slice(i, i + 7)) ? (command(), fence(delimiter())) : [];
        return `<mrow>${[...open, ...inner, ...close].join('')}</mrow>`;
      }
      if (name === 'right' || name === 'big' || name === 'Big' || name === 'bigg' || name === 'Bigg' || name === 'bigl' || name === 'bigr' || name === 'Bigl' || name === 'Bigr') {
        const delim = delimiter();
        return delim ? mo(delim, name === 'right' ? ' stretchy="true"' : '') : '';
      }
      if (name === 'begin') {
        const env = rawGroup() || '';
        const body = environment(env);
        return body;
      }
      if (name === 'end') { rawGroup(); return ''; }
      if (name === 'displaystyle' || name === 'textstyle' || name === 'limits' || name === 'nolimits') return '';
      // An unknown command stays readable as its name.
      return `<mtext>${esc(`\\${name}`)}</mtext>`;
    }
    i++;
    if (char === '-') return mo('−');
    if (char === '*') return mo('∗');
    if (char === "'") return mo('′');
    if (char === '~') return '<mspace width="0.25em"></mspace>';
    if (OPEN.includes(char) || CLOSE.includes(char)) return mo(char, ' stretchy="false"');
    return mo(char);
  }
  // \begin{matrix} … \end{matrix} (also pmatrix, bmatrix, cases, aligned): rows by \\, cells by &.
  function environment(env) {
    const rows = [[[]]];
    while (i < source.length) {
      skipSpace();
      if (source.startsWith('\\end', i)) { i += 4; rawGroup(); break; }
      if (source[i] === '&') { i++; rows[rows.length - 1].push([]); continue; }
      if (source.startsWith('\\\\', i)) { i += 2; rows.push([[]]); continue; }
      const piece = scripted();
      if (piece === null) { if (source[i] === '}') i++; continue; }
      const cells = rows[rows.length - 1];
      cells[cells.length - 1].push(piece);
    }
    const table = `<mtable${/^(?:aligned|align\*?|split|cases)$/.test(env) ? ' columnalign="right left"' : ''}>${rows.filter(cells => cells.some(cell => cell.length)).map(cells => `<mtr>${cells.map(cell => `<mtd>${row(cell.length ? cell : ['<mrow></mrow>'])}</mtd>`).join('')}</mtr>`).join('')}</mtable>`;
    const fence = { pmatrix: ['(', ')'], bmatrix: ['[', ']'], Bmatrix: ['{', '}'], vmatrix: ['|', '|'], Vmatrix: ['‖', '‖'], cases: ['{', ''] }[env];
    return fence ? `<mrow>${mo(fence[0])}${table}${fence[1] ? mo(fence[1]) : ''}</mrow>` : table;
  }
  // An atom with its ^ and _ scripts.
  function scripted() {
    const start = i;
    let base = atom();
    if (base === null) return null;
    const name = /^\\([A-Za-z]+)/.exec(source.slice(start).trimStart())?.[1];
    const under = display && (LARGE[name] && !/int$/.test(name) || LIMIT_FUNCTIONS.has(name));
    let sub = null, sup = null;
    for (;;) {
      skipSpace();
      if (source[i] === '_' && sub === null) { i++; sub = argument(); continue; }
      if (source[i] === '^' && sup === null) { i++; sup = argument(); continue; }
      if (source[i] === "'" && sup === null) { let primes = ''; while (source[i] === "'") { primes += '′'; i++; } sup = mo(primes); continue; }
      break;
    }
    if (base === '') base = '<mrow></mrow>';
    if (sub !== null && sup !== null) return under ? `<munderover>${base}${sub}${sup}</munderover>` : `<msubsup>${base}${sub}${sup}</msubsup>`;
    if (sub !== null) return under ? `<munder>${base}${sub}</munder>` : `<msub>${base}${sub}</msub>`;
    if (sup !== null) return under ? `<mover>${base}${sup}</mover>` : `<msup>${base}${sup}</msup>`;
    return base;
  }
  function sequence(until) {
    const parts = [];
    if (++depth > MAX_DEPTH) { depth--; const rest = source.slice(i); i = source.length; return [`<mtext>${esc(rest)}</mtext>`]; }
    while (i < source.length) {
      skipSpace();
      if (until === FENCE_END ? FENCE_END.test(source.slice(i, i + 7)) : until && source[i] === until) break;
      if (!until && source[i] === '}') { i++; continue; }
      if (source[i] === '&') { i++; continue; }
      const piece = scripted();
      if (piece === null) { if (i < source.length && source[i] !== until) i++; continue; }
      // A sign after "=", "(" or another operator belongs to its number ("b = −5"), without the gaps of a minus between two terms.
      const sign = /^<mo>[−+±∓]<\/mo>$/.test(piece) && /^<mo/.test(parts.at(-1) || '') && !/[)\]}⟩!°′]<\/mo>$/.test(parts.at(-1));
      if (piece) parts.push(sign ? piece.replace('<mo>', '<mo form="prefix">') : piece);
    }
    depth--;
    return parts;
  }
  return row(sequence(null));
}

// A formula that starts with a number and has spaces in it ("$10 or 20$") is two prices unless a math sign stands in it.
const MATH_SIGN = /[\\^_=+\-*/<>{}()[\]|!·×÷≈≠≤≥±]|\d\s*:\s*\d/;

/**
 * The inline formula that starts at text[index] ("$…$" or "\(…\)"), or null. A price or a shell variable is not a formula:
 * - the opening "$" needs a character right after it and no digit or letter right before it ("10$/Monat", "US$5", "5$-10$");
 * - "${NAME}" is a shell variable, unless TeX with "^", "_" or "\" follows up to a closing "$" ("${x}^2$") that no other
 *   variable, command substitution or special parameter follows and that does not end on "_" or "/" ("${SRC}_old/$(date)",
 *   "${A}_$?" stay text);
 * - the closing "$" needs a character right before it and no digit or letter after it ("$5 und $10");
 * - "letter" means a letter of a script that puts spaces between words (Latin, Greek, Cyrillic): Chinese and Japanese text has no
 *   space around a formula ("公式$a^2$。");
 * - a formula that starts with a number and has spaces needs a math sign ("$10 or 20$" stays text, "$2 + 3 = 5$" and "$12 : 5$" are formulas);
 * - a formula stays on one line.
 * So "5 $ und 10 $", "$5 und $10" and "Abo 10$/Monat, Jahresabo 100$" stay text, while "$a^2+b^2=c^2$" and "$3$" are formulas.
 * Returns { tex, length }.
 */
const WORD = /[\p{Script=Latin}\p{Script=Greek}\p{Script=Cyrillic}\p{N}]/u;
const SHELL_VAR = /^\{[A-Za-z_]\w*\}/;
const SHELL_AFTER = /[([{@#]/;
export function inlineMathAt(text, index) {
  if (text[index] === '\\' && text[index + 1] === '(') {
    const end = text.indexOf('\\)', index + 2);
    if (end > index + 2 && !text.slice(index + 2, end).includes('\n')) return { tex: text.slice(index + 2, end), length: end + 2 - index };
    return null;
  }
  if (text[index] !== '$' || text[index + 1] === '$' || text[index - 1] === '$' || text[index - 1] === '\\') return null;
  if (WORD.test(text[index - 1] || '')) return null;
  const first = text[index + 1];
  if (!first || /\s/.test(first)) return null;
  const shell = SHELL_VAR.test(text.slice(index + 1));
  for (let j = index + 1; j < text.length; j++) {
    const char = text[j];
    if (char === '\n') return null;
    if (char === '\\') { j++; continue; }
    if (char !== '$') continue;
    if (/\s/.test(text[j - 1]) || WORD.test(text[j + 1] || '') || text[j + 1] === '$') return null;
    const tex = text.slice(index + 1, j);
    // Shell again at the closing "$": a path or name that ends in "_" or "/" before it ("${A}_$?", "${SRC}_old/$@"; a formula
    // never ends on a bare operator), another variable ("${A}_x/${B}"), or a shell mark after it that cannot end a sentence
    // ("$(date)", "$[1+2]", "$@", "$#"). "?", "!", "*" and quotes can ("Ist es ${x}^2$?", "**${x}^2$**", "\"${x}^2$\""): formulas.
    if (shell && (/[_/]$/.test(tex) || SHELL_VAR.test(text.slice(j + 1)) || SHELL_AFTER.test(text[j + 1] || '') || !/[\\^_]/.test(tex))) return null;
    if (/^[\d.,]/.test(tex) && /\s/.test(tex) && !MATH_SIGN.test(tex)) return null;
    return { tex, length: j + 1 - index };
  }
  return null;
}

/**
 * The formula in a sentence that starts at text[index]: "$$…$$" (a block formula of its own) or an inline one (inlineMathAt).
 * Returns { tex, length, display } or null. The renderer (inlineMarkdown) and the streaming repair (withoutMath) both use it.
 */
export function sentenceMathAt(text, index) {
  if (text[index] === '$' && text[index + 1] === '$') {
    const display = /^\$\$(?=\S)([^$]+?)\$\$/.exec(text.slice(index));
    return display ? { tex: display[1], length: display[0].length, display: true } : null;
  }
  const math = inlineMathAt(text, index);
  return math ? { ...math, display: false } : null;
}

/**
 * The text with its formulas taken out, for counting markdown marks outside them: a "$$ … $$" block (also over several lines, as
 * blockMathAt reads it) and the formulas of a sentence (sentenceMathAt). "\$" stays as it stands.
 */
export function withoutMath(text) {
  let out = '';
  for (let i = 0; i < text.length;) {
    if (text[i] === '\\' && text[i + 1] === '$') { out += '\\$'; i += 2; continue; }
    const block = text[i] === '$' && text[i + 1] === '$' && /^\$\$[^$]*\$\$/.exec(text.slice(i));
    const math = block ? { length: block[0].length } : (text[i] === '$' || text[i] === '\\') && sentenceMathAt(text, i);
    if (math) { i += math.length; continue; }
    out += text[i++];
  }
  return out;
}

/**
 * A block formula that starts at lines[index]: "$$ … $$" on one line or over several lines, or "\[ … \]".
 * Returns { tex, end } (end: the index after the last line), or null when the block is not closed (a streaming answer
 * shows the text until the closing mark arrives).
 */
export function blockMathAt(lines, index) {
  const first = lines[index].trim();
  const [open, close] = first.startsWith('$$') ? ['$$', '$$'] : first.startsWith('\\[') ? ['\\[', '\\]'] : [];
  if (!open) return null;
  const rest = first.slice(open.length);
  if (rest.trimEnd().endsWith(close) && rest.trim().length >= close.length) {
    const tex = rest.trimEnd().slice(0, -close.length);
    return tex.trim() ? { tex, end: index + 1 } : null;
  }
  if (rest.includes(close)) return null; // "$$x$$ and more" is a sentence
  const body = [rest];
  for (let j = index + 1; j < lines.length; j++) {
    const line = lines[j].trimEnd();
    if (line.endsWith(close)) { body.push(line.slice(0, -close.length)); const tex = body.join('\n'); return tex.trim() ? { tex, end: j + 1 } : null; }
    if (!line.trim()) return null; // a blank line ends the paragraph: not a formula
    body.push(line);
  }
  return null;
}

const RAISED = Object.fromEntries([...'0123456789+-'].map((char, k) => [char, [...'⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻'][k]]));
/** A formula as plain letters for one-line places (the preview in the chat list): "x_1 = \frac{a}{2}" reads "x1 = a/2". */
function plainMath(tex) {
  const group = '\\{([^{}]*)\\}';
  const part = text => /^[\p{L}\p{N}.,²³√]*$/u.test(text.trim()) ? text.trim() : `(${text.trim()})`;
  let out = tex, before;
  do {
    before = out;
    out = out.replace(new RegExp(`\\\\[dt]?frac\\s*${group}\\s*${group}`, 'g'), (_, a, b) => `${part(a)}/${part(b)}`)
      .replace(new RegExp(`\\\\sqrt\\s*${group}`, 'g'), (_, a) => `√${part(a)}`)
      .replace(/\^(?:\{([\d+-]+)\}|(\d))/g, (_, many, one) => [...(many || one)].map(char => RAISED[char]).join(''))
      .replace(new RegExp(`\\\\(?:text|mathrm|mathbf|operatorname)\\s*${group}`, 'g'), '$1');
  } while (out !== before);
  return out.replace(/\\([A-Za-z]+) ?/g, (_, name) => { const sign = OPERATORS[name] || LARGE[name] || GREEK[name]; return sign ? `${sign} ` : FUNCTIONS.has(name) || LIMIT_FUNCTIONS.has(name) ? `${name} ` : ''; })
    .replace(/\\[,:;> ]/g, ' ').replace(/[{}_\\]/g, '');
}

// Where the server cuts a preview (adapters::short).
const PREVIEW_LENGTH = 120;
/** The text with every formula as plain letters. A preview cut in the middle of a formula ends before it. */
export function mathAsText(text) {
  const cut = text.length === PREVIEW_LENGTH || text.endsWith('…');
  let out = '';
  for (let i = 0; i < text.length;) {
    const math = (text[i] === '$' || text[i] === '\\') && sentenceMathAt(text, i);
    if (math) { out += plainMath(math.tex); i += math.length; continue; }
    if (cut && text[i] === '$' && /^\$\$?[^\s$\d][^$]*[\\^=][^$]*$/.test(text.slice(i))) return `${out.trimEnd()} …`;
    out += text[i++];
  }
  return out;
}
