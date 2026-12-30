// HeroUI Pro Markdown (ADR 19), rebuilt as a plain ES module: AI answers with headings, lists,
// tables, quotes, inline code and fenced code blocks (core/code-block.js), split into memoized
// blocks so a streaming answer only re-renders the blocks that changed. Streaming also repairs
// unclosed markdown and shows a caret (HeroUI's Streamdown option).
// Anatomy (HeroUI): .markdown > .markdown__block (one per block), .markdown__inline-code,
// .markdown__code-language. The parser is the one chat.js used (same rules: file path chips,
// "datei:" links, task lists, table alignment, https-only links), so nothing the chat shows is lost.
// $…$ and $$…$$ formulas (core/math.js) and ```mermaid flowcharts (core/diagram.js).
import { esc, copyText } from './ui.js';
import { withoutLine } from './mac-file.js';
import { svg, brandLogo } from './icons.js';
import { t } from './i18n.js';
import { codeBlockHtml, handleCodeBlockClick, isText } from './code-block.js';
import { MARKS } from './brand-marks.js';
import { byDomain, hostOf, logoSrc, siteLabel } from './brand-logos.js';
import { texToMathml, sentenceMathAt, blockMathAt, mathAsText } from './math.js';
import { mermaidSvg } from './diagram.js';

const safeUrl = value => { try { const url = new URL(value); return url.protocol === 'https:' ? esc(url.href) : '#'; } catch { return '#'; } };

// Links in a chat answer are words in the text colour with a faint underline and the site's icon, not a card (maintainer
// 2026-12-17; before: the accent colour): a bare URL shows only the site's name
// ("Amazon" for https://www.amazon.de/dp/…), a Markdown link its own words. The full address is in the tooltip.
const SECOND_LEVEL = new Set(['co', 'com', 'net', 'org', 'gov', 'edu', 'ac', 'or', 'ne', 'go']);
// Hosts where every subdomain is someone else's site: the name is the subdomain ("Anna" for anna.github.io, not "Github").
const SHARED_HOSTS = ['github.io', 'gitlab.io', 'pages.dev', 'vercel.app', 'netlify.app', 'web.app', 'firebaseapp.com', 'herokuapp.com',
  'blogspot.com', 'wordpress.com', 'substack.com', 'notion.site', 'wixsite.com', 'carrd.co', 'framer.website', 'webflow.io', 'glitch.me'];
/** "Amazon" for "https://www.amazon.de/dp/B0", "Bbc" for "https://news.bbc.co.uk/x", "München" for "https://www.münchen.de", "Anna" for
 *  "https://anna.github.io/x"; '' for anything that is not https. The host comes from the written address, so a name with umlauts stays
 *  readable (the URL parser would turn it into "xn--…"). */
export function siteName(href) {
  let url;
  try { url = new URL(href); } catch { return ''; }
  if (url.protocol !== 'https:') return '';
  // The browser's host is the truth: "evil.com\@amazon.de" and "x@amazon.com@3627733000" open evil.com and an IP address.
  const parsed = url.hostname.replace(/\.$/, '');
  if (!parsed || /^[\d.]+$|^\[/.test(parsed)) return parsed;
  // The written host keeps umlauts ("münchen.de", the browser's is punycode). It is used only when it names the very same
  // host and every letter is Latin; otherwise the browser's host is shown whole, so a Cyrillic "а" in "аmazon" shows as xn--….
  const written = String(href).slice(8).split(/[/?#\\]/)[0];
  let host = parsed;
  if (!written.includes('@')) {
    const candidate = written.replace(/:\d*$/, '').replace(/\.$/, '').toLocaleLowerCase();
    try {
      if (new URL(`https://${candidate}`).hostname.replace(/\.$/, '') === parsed && /^[\p{Script=Latin}\d.-]+$/u.test(candidate)) host = candidate;
    } catch { /* the browser's host stays */ }
  }
  if (host.split('.').some(label => label.startsWith('xn--'))) return parsed;
  host = host.replace(/^www\./, '');
  const labels = host.split('.');
  if (labels.length < 2) return host;
  const shared = SHARED_HOSTS.find(suffix => host.endsWith(`.${suffix}`));
  let index = shared ? labels.length - shared.split('.').length - 1 : labels.length - 2;
  if (!shared && index > 0 && labels[labels.length - 1].length === 2 && SECOND_LEVEL.has(labels[index])) index--;
  const name = labels[Math.max(0, index)];
  return name.charAt(0).toLocaleUpperCase() + name.slice(1);
}
// A link text that is an address: an optional scheme, a host with a top-level domain of letters, an optional path. "Node.js" is a name.
const ADDRESS_LABEL = /^(?:https?:\/\/)?(?:[\p{L}\d-]+\.)+(?!js$)\p{L}{2,}(?::\d+)?(?:[/?#]\S*)?$/iu;
// The site's icon in front of a chat link: a vendored mark in the text colour (GitHub, Simple Icons), else the site's own
// favicon if the server already keeps it for a card (GET /api/logos/{domain}?cached=1), else a globe. A link never makes the server call
// the site: the words may come from a page that slipped Orbi a link to a subdomain of its own, and the call would tell it the message was
// read (crates/server/src/logos.rs). A favicon the server does not have removes itself (core/brand-logos.js), and the globe underneath
// shows. Not .brand-site: that is the card tile.
const THEMED_MARKS = new Set(['github', 'notion', 'slack', 'cursor']);
export function linkIconHtml(href) {
  const host = hostOf(href), label = siteLabel(host);
  const box = (inner, extra = '') => `<span class="markdown__link-icon${extra}" data-slot="markdown-link-icon" aria-hidden="true">${inner}</span>`;
  if (THEMED_MARKS.has(label)) return box(brandLogo(label, 14));
  const mark = host && byDomain(host);
  if (mark && MARKS[mark]?.d) return box(`<svg width="14" height="14" viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path fill="currentColor" d="${esc(MARKS[mark].d)}"/></svg>`);
  if (!host) return box(svg('globe', 14));
  const src = logoSrc(host, true);
  return box(src ? `${svg('globe', 14)}<img src="${src}" alt="" data-logo loading="lazy" decoding="async">` : svg('globe', 14));
}
// The address of a Markdown link: no spaces, and a bracket pair inside it belongs to it ("…-(458)/"), so it does not end there.
const LINK_URL = String.raw`(?:[^()\s]|\([^()\s]*\))+`;
const IMAGE_LINK = new RegExp(String.raw`^!\[([^\]]*)\]\((https:\/\/${LINK_URL})\)`, 'i');
const TEXT_LINK = new RegExp(String.raw`^\[([^\]]+)\]\((https:\/\/|mailto:)(${LINK_URL})\)`, 'i');
const ANY_LINK = /!?\[([^\]]*)\]\((?:[^()]|\([^()]*\))*\)/g;
const linkHtml = (href, label) => `<a class="markdown__link" data-slot="markdown-link" href="${safeUrl(href)}" title="${esc(href)}" target="_blank" rel="noopener noreferrer">${linkIconHtml(href)}<span data-slot="markdown-link-text">${label}</span></a>`;

// File paths in `inline code` become a soft chip: file icon and the bold file name (the folder is only in the tooltip); a press copies the path.
const ABS_PATH = /^(?:~\/|\/)[^\n]+$/;
const ROOTS = 'Users|home|opt|etc|var|tmp|Volumes|Library|Applications|root|srv|mnt|workspace|workspaces|orbitbot';
// What a name in plain text may hold besides marks: ASCII word characters, Latin letters ("Prüfung", "Größe") and the combining
// marks of a decomposed umlaut, as the Mac writes file names. Needs the "u" flag. Other scripts stay a word boundary.
const NAME = '\\w\\p{Script=Latin}\\p{M}';
const NAME_BEFORE = new RegExp(`[${NAME}@/.~:#$%&=+-]`, 'u');
// Absolute / home paths in plain text, any depth, with or without an extension; a space or a closing mark ends a path.
const SEGMENT = `/\\.?[${NAME}@+%-]+(?:\\.[${NAME}@+%-]+)*`;
const BARE_PATH = new RegExp(`^(?:~|/(?:${ROOTS}))(?:${SEGMENT})+/?(?::\\d+(?::\\d+)?)?(?=$|[\\s,;!?)\\]"']|\\.(?:\\s|$))`, 'u');
// File names with a common extension in plain text (chat.js, README.md, src/lib.rs:12). Product names (Node.js) are not files.
const EXTENSIONS = 'js|mjs|cjs|jsx|ts|tsx|css|scss|html|json|jsonc|md|mdx|toml|yaml|yml|rs|py|rb|go|sh|zsh|swift|kt|java|cpp|txt|log|csv|sql|plist|lock|png|jpe?g|gif|webp|svg|pdf|xml';
const FILE_NAME = new RegExp(`(?:(?:\\.{1,2}/)?[${NAME}@+-][${NAME}@.+-]*/)*[${NAME}@+-][${NAME}@+-]*(?:\\.[${NAME}@+-]+)*\\.(?:${EXTENSIONS})(?::\\d+(?::\\d+)?)?(?!\\.?[${NAME}@/-])`, 'uy');
const PRODUCT = /^(?:node|vue|next|nuxt|three|d3|react|express|alpine|ember|backbone|chart|p5|socket|angular|dojo|ext|moment|knockout)\.js$/i;
// Inline code that is a shell command, not a path: a known command word, a flag, a pipe or redirect, a "$ " prompt.
const COMMAND = /^\$\s|^(?:cd|ls|cat|rm|cp|mv|mkdir|touch|open|git|npm|npx|cargo|brew|sudo|curl|ssh|scp|node|python3?|bash|sh|make|tar|grep|find|echo|chmod|kill|pkill|killall|docker|tauri|rustup|systemctl|launchctl|swift|xcodebuild|botctl)\s|\s--?[A-Za-z]|\s(?:\|\||&&|[|;>])\s|\$\(/;
export const looksLikeCommand = code => COMMAND.test(code);
const FILE_PATH = new RegExp(`^(?:(?:~|\\.{1,2})?/)?(?:[${NAME}@.+-]+/)+[${NAME}@.+-]*(?::\\d+(?::\\d+)?)?$|^[${NAME}@+-][${NAME}@.+-]*\\.[A-Za-z][A-Za-z0-9]{0,7}(?::\\d+(?::\\d+)?)?$`, 'u');
// In inline code a "/" alone does not make a path ("origin/main", "/compact", "1/2", "km/h"): it needs a start a path has, a
// closing "/" or a file name with an ending. The chip shows only the last part, so anything else must stay whole.
const ROOTED = new RegExp(`^(?:~/|\\.{1,2}/|/(?:${ROOTS}|usr|private|System)(?:/|$))`);
const isPath = code => (FILE_PATH.test(code) || ABS_PATH.test(code))
  && (!code.includes('/') || ROOTED.test(code) || code.endsWith('/') || /\.[A-Za-z][A-Za-z0-9]{0,7}$/.test(withoutLine(code)));
const CHIP_ICONS = { image: /\.(png|jpe?g|gif|webp|heic|tiff?|svg)$/i, video: /\.(mp4|mov|m4v|webm)$/i, music: /\.(mp3|m4a|wav|aac|flac)$/i };
const chipIcon = path => Object.keys(CHIP_ICONS).find(name => CHIP_ICONS[name].test(path)) || 'file';
/** The path chip markup (data-path is what a press copies; the folder shows only in the tooltip). */
export function pathChipHtml(raw, label) {
  const path = withoutLine(raw), line = raw.slice(path.length);
  const cut = path.replace(/\/$/, '').lastIndexOf('/') + 1, name = path.slice(cut).replace(/\/$/, '') || path;
  const text = label ? `<b>${esc(label)}</b>` : `<b>${esc(name)}</b>${line ? `<em>${esc(line)}</em>` : ''}`;
  return `<code class="markdown__inline-code" data-slot="markdown-path" data-path="${esc(path)}" role="button" tabindex="0" title="${esc(path)}" aria-label="${esc(t('Pfad kopieren', 'Copy path'))}: ${esc(label || name)}">${svg(chipIcon(path), 14)}<span data-slot="markdown-path-text">${text}</span></code>`;
}

const wordChar = char => !!char && /[\p{L}\p{N}]/u.test(char);
// The target of a link, "](https://…)" or "](datei:…)": marks inside it are part of the address.
const LINK_TARGET = /\]\((?:[^()\n]|\([^()\n]*\))*\)/y;
/** What stands at `i` and never holds emphasis marks (an escaped mark, inline code, a formula, a link's address): its length, else 0. */
function solidAt(text, i, math) {
  const char = text[i];
  if (math && (char === '$' || (char === '\\' && text[i + 1] === '('))) { const formula = sentenceMathAt(text, i); if (formula) return formula.length; }
  if (char === '\\') return 2;
  if (char === '`') { const end = text.indexOf('`', i + 1); return end > i + 1 ? end + 1 - i : 0; }
  if (char === ']') { LINK_TARGET.lastIndex = i; const target = LINK_TARGET.exec(text); return target ? target[0].length : 0; }
  return 0;
}
const signChar = char => !!char && !wordChar(char) && !/\s/.test(char);
/**
 * The run of equal marks ("*", "**", "***", "__", "~~") at `i`: its length and whether it may open or close, as in CommonMark; "_" not
 * inside a word. `both`: it touches something on both sides and could open there ("a**b", "(**b"), so closing is only one reading.
 */
function markRun(text, i, from = 0) {
  const char = text[i];
  let size = 1;
  while (text[i + size] === char) size++;
  const before = i > from ? text[i - 1] : '', after = text[i + size] || '', solo = char === '~' && size !== 2;
  const left = !!after && !/\s/.test(after) && !(signChar(after) && wordChar(before));
  return {
    char, size, both: left && !!before && !/\s/.test(before),
    opens: !solo && !!after && !/\s/.test(after) && !(char === '_' && wordChar(text[i - 1])),
    closes: !solo && !!before && !/\s/.test(before) && !(char === '_' && wordChar(after)),
  };
}
/**
 * CommonMark's rule of three: a mark that could open or close does not pair with one when their lengths add up to a multiple of three.
 * So the "**" in "*Puella**e** …*" opens bold inside the italics instead of closing them with half of itself.
 */
const pairs = (mark, run) => !((mark.both || run.both) && (mark.full + run.size) % 3 === 0 && (mark.full % 3 || run.size % 3));
/**
 * Lets a run close marks in `open` ([{ char, size, full, both }], the innermost last; full: how long its run was) and then open what
 * is left of it. Bold in italics works both ways, and "***" closes or opens both at once. Returns how many characters it used until
 * the outermost mark was closed (-1: it is still open) and whether everything matched without a mark left over.
 */
function applyRun(open, run) {
  let left = run.size, clean = true;
  while (run.closes && left && open.length) {
    const same = open.map((mark, at) => ({ ...mark, at })).filter(mark => mark.char === run.char && pairs(mark, run)).reverse();
    if (!same.length) break;
    let sum = 0, count = 0;
    while (count < same.length && sum < left) sum += same[count++].size;
    let hit = same[0];
    if (sum !== left) {
      const exact = same.find(mark => mark.size === left);
      if (exact) hit = exact;
      else if (hit.size > 2 && left < hit.size) { open.length = hit.at + 1; open[hit.at] = { ...open[hit.at], size: hit.size - left }; left = 0; break; }
      else if (hit.size > left) break;
    }
    if (hit.at < open.length - 1) clean = false;
    open.length = hit.at; left -= hit.size;
    if (!open.length) return { used: run.size - left, clean: clean && !left };
  }
  if (left && run.opens) open.push({ char: run.char, size: left, full: run.size, both: run.both });
  return { used: -1, clean };
}
/** Where the mark of `size` characters (part of the run `opener`) whose content starts at `from` is closed: { end, clean } (end: the closing mark's first character); end -1: nowhere, `closers` says whether any mark of its kind could close at all. */
function closingMark(text, from, opener, size, math) {
  const char = opener.char, open = [{ char, size, full: opener.size, both: opener.both }];
  let clean = true, closers = false;
  for (let i = from; i < text.length;) {
    const solid = solidAt(text, i, math);
    if (solid) { i += solid; continue; }
    if (!'*_~'.includes(text[i])) { i++; continue; }
    const run = markRun(text, i, from), done = applyRun(open, run);
    clean &&= done.clean;
    closers ||= run.char === char && run.closes;
    if (done.used >= 0) return { end: i + done.used - size, clean };
    i += run.size;
  }
  return { end: -1, clean: false, closers };
}

/** Inline markdown → HTML. options.paths (default true): path chips; options.sourceChips: chat links, a word in the accent colour (bare URLs show the site's name). */
export function inlineMarkdown(text, options = {}) {
  const paths = options.paths !== false;
  let out = '', plain = '';
  const flush = () => { if (plain) out += esc(plain); plain = ''; };
  const word = wordChar, hopeless = new Set();
  for (let i = 0; i < text.length;) {
    const char = text[i];
    // A formula first, so "_" and "*" inside it are not emphasis; "$$…$$" in a sentence is a block formula of its own.
    if (options.math !== false && (char === '$' || (char === '\\' && text[i + 1] === '('))) {
      const math = sentenceMathAt(text, i);
      if (math) { flush(); out += texToMathml(math.tex, math.display); i += math.length; continue; }
    }
    if (char === '\\' && i + 1 < text.length && /[\\`*_{}[\]()#+\-.!~>|$]/.test(text[i + 1])) { plain += text[i + 1]; i += 2; continue; }
    if (char === '`') {
      const end = text.indexOf('`', i + 1);
      if (end > i + 1) { flush(); const code = text.slice(i + 1, end); out += paths && !COMMAND.test(code) && isPath(code) && code.length < 200 ? pathChipHtml(code) : `<code class="markdown__inline-code">${esc(code)}</code>`; i = end + 1; continue; }
    }
    if (paths && word(char) && !NAME_BEFORE.test(text[i - 1] || ' ')) {
      FILE_NAME.lastIndex = i;
      const file = FILE_NAME.exec(text);
      if (file && !PRODUCT.test(file[0]) && !/^[\d.]+$/.test(file[0])) { flush(); out += pathChipHtml(file[0]); i += file[0].length; continue; }
    }
    if (char === '*' || char === '_' || char === '~') {
      const run = markRun(text, i);
      // "***a** b*" is italics around bold, "***a* b**" the other way round: the reading in which every mark finds its partner wins.
      const found = run.opens && !hopeless.has(char) ? (run.size === 1 ? [1] : run.size === 2 ? [2] : [2, 1])
        .map(size => ({ size, ...closingMark(text, i + size, run, size, options.math !== false) })) : [];
      // No mark of this kind closes from here on: later ones are text without looking again.
      if (found.length && found.every(one => one.end < 0 && !one.closers)) hopeless.add(char);
      const mark = found.find(one => one.clean) || found.find(one => one.end >= 0);
      if (mark) {
        flush(); const tag = char === '~' ? 's' : mark.size === 2 ? 'strong' : 'em';
        out += `<${tag}>${inlineMarkdown(text.slice(i + mark.size, mark.end), options)}</${tag}>`; i = mark.end + mark.size; continue;
      }
      // Marks that cannot open anything stay text as one run, so a long line of them is not looked at again and again.
      if (!run.opens && char !== '~') { plain += char.repeat(run.size); i += run.size; continue; }
    }
    if (char === '!' && text[i + 1] === '[') {
      const match = IMAGE_LINK.exec(text.slice(i));
      if (match) { flush(); out += `<a href="${safeUrl(match[2])}" target="_blank" rel="noopener noreferrer">${esc(match[1] || t('Bild öffnen', 'Open image'))}</a>`; i += match[0].length; continue; }
    }
    if (paths && (char === '/' || char === '~') && !word(text[i - 1]) && text[i - 1] !== '/') {
      const rest = text.slice(i), bare = BARE_PATH.exec(rest);
      if (bare) { flush(); out += pathChipHtml(bare[0]); i += bare[0].length; continue; }
    }
    if (char === '[') {
      const file = /^\[([^\]]*)\]\(datei:((?:[^()\n]|\([^()\n]*\))+)\)/.exec(text.slice(i));
      if (file) { flush(); out += pathChipHtml(file[2], file[1].trim()); i += file[0].length; continue; }
      const match = TEXT_LINK.exec(text.slice(i));
      if (match && options.sourceChips && match[2].toLowerCase() === 'https://') {
        flush();
        const href = match[2] + match[3];
        // A label that is itself an address ("learn.chatgpt.com") shows only the site's name, like a bare link: the name the
        // user asked for, and always the site the link really opens ("[amazon.de](https://evil.com)" reads "Evil").
        const label = ADDRESS_LABEL.test(match[1].replace(/[*_~`]/g, '').trim()) ? esc(siteName(href) || match[1]) : inlineMarkdown(match[1], { ...options, paths: false, links: false });
        out += linkHtml(href, label); i += match[0].length; continue;
      }
      // links: false: a URL in the link text stays text (a second <a> would split the link and point elsewhere).
      if (match) { flush(); out += `<a href="${esc(match[2] + match[3])}" target="_blank" rel="noopener noreferrer">${inlineMarkdown(match[1], { ...options, paths: false, links: false })}</a>`; i += match[0].length; continue; }
    }
    if (char === 'h' && options.links !== false && text.slice(i, i + 8) === 'https://' && !word(text[i - 1])) {
      const match = /^https:\/\/[^\s<>]+/.exec(text.slice(i));
      if (match) {
        const href = match[0].replace(/[.,;:!?)\]]+$/, '');
        flush(); out += options.sourceChips ? linkHtml(href, esc(siteName(href) || href)) : `<a href="${safeUrl(href)}" target="_blank" rel="noopener noreferrer">${esc(href)}</a>`; i += href.length; continue;
      }
    }
    plain += char; i++;
  }
  flush();
  return out.replace(/\n/g, '<br>');
}

const TABLE_RULE = /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/;
const cells = line => line.trim().replace(/^\|/, '').replace(/\|$/, '').split(/(?<!\\)\|/).map(cell => cell.trim().replace(/\\\|/g, '|'));
const ITEM = /^(\s*)([-*+]|\d+[.)])\s+(.*)$/;

// An opening fence: the marks, the language, and what models add behind it ("{1,3}", title="app.js", a file name), which is
// ignored. Other words behind it keep the line text.
const FENCE = /^(\s*)(`{3,}|~{3,})\s*(?!\s)([\w+#.-]*)(?:\s*\{[^{}`~]*\}|\s+(?:[\w-]+=(?:"[^"`~]*"|'[^'`~]*'|[^\s`~"'{}]+)|[^\s`~{}=]*\.[A-Za-z0-9]{1,8}))*\s*$/;
/**
 * The code block that opens at lines[i] → { code, language, closed, end } (end: the line after it), else null. It closes with at
 * least as many of the same marks and nothing else; each code line loses at most the indent of the opening line. `first` stands in
 * for lines[i].
 */
function readFence(lines, i, first = lines[i]) {
  const open = FENCE.exec(first);
  if (!open) return null;
  const [, indent, marks, language] = open, close = new RegExp(`^\\s*${marks[0]}{${marks.length},}\\s*$`), margin = new RegExp(`^[ \\t]{0,${indent.length}}`);
  const code = [];
  let end = i + 1;
  while (end < lines.length && !close.test(lines[end])) code.push(lines[end++].replace(margin, ''));
  const closed = end < lines.length;
  return { code: code.join('\n'), language, closed, end: closed ? end + 1 : end };
}

/** The code block that opens right behind a list marker ("- ```sh", "- [ ] ```sh"), else null: its closing line must not open a block of its own. */
function itemFence(lines, i) {
  const item = ITEM.exec(lines[i]);
  return item && readFence(lines, i, ' '.repeat(lines[i].length - item[3].length) + item[3].replace(/^\[[ xX]\]\s+/, ''));
}

/** Nested <ul>/<ol> from flat items { depth, ordered, start, parts, task }; a part is Markdown text or the { html } of a code block. */
function listHtml(items, inline) {
  let index = 0;
  const level = depth => {
    const first = items[index], ordered = first.ordered;
    let html = '', tasks = false, expected = first.start, previous = null;
    while (index < items.length && items[index].depth >= depth) {
      const item = items[index];
      if (item.depth > depth) { html = html.replace(/<\/li>$/, ''); html += `${level(item.depth)}</li>`; continue; }
      if (item.ordered !== ordered) break;
      const box = item.task ? `<input type="checkbox" disabled${item.task === 'done' ? ' checked' : ''} aria-label="${item.task === 'done' ? t('Erledigt', 'Done') : t('Offen', 'Open')}"> ` : '';
      // A number that does not count on keeps its own ("3., 7., 12. Januar"); "1." on every line still counts up.
      let value = '';
      if (ordered && item.start !== expected && !(item.start === 1 && previous === 1)) { value = ` value="${item.start}"`; expected = item.start; }
      expected++; previous = item.start;
      html += `<li${value}${item.task ? ' class="task-list-item"' : ''}>${box}${item.parts.map(part => typeof part === 'string' ? inline(part) : part.html).join('')}</li>`;
      tasks ||= !!item.task;
      index++;
    }
    const open = ordered ? `<ol${first.start !== 1 ? ` start="${first.start}"` : ''}>` : `<ul${tasks ? ' class="contains-task-list"' : ''}>`;
    return `${open}${html}${ordered ? '</ol>' : '</ul>'}`;
  };
  let out = '';
  while (index < items.length) out += level(items[index].depth);
  return out;
}

/**
 * Markdown → blocks [{ src, html }]: src is the block's source text (the memo key), html its markup.
 * Options: paths, sourceChips (see inlineMarkdown), copy (code block copy buttons, default true), math ($…$ formulas, default true),
 * diagrams (```mermaid flowcharts, default true).
 */
export function parseBlocks(text, options = {}) {
  const inline = value => inlineMarkdown(value, options);
  const fenceHtml = ({ code, language }) => codeBlockHtml({ code, language, header: false, copy: options.copy !== false, prose: isText(code, language) });
  const lines = String(text || '').replace(/\r\n?/g, '\n').split('\n');
  const blocks = [];
  let paragraph = [];
  const add = (start, end, html) => blocks.push({ src: lines.slice(start, end).join('\n'), html });
  let paragraphStart = 0;
  const flush = () => { if (paragraph.length) add(paragraphStart, paragraphStart + paragraph.length, `<p>${inline(paragraph.join('\n'))}</p>`); paragraph = []; };
  for (let i = 0; i < lines.length;) {
    const line = lines[i], start = i, fence = readFence(lines, i);
    if (fence) {
      flush(); i = fence.end;
      // A finished ```mermaid flowchart is drawn; while it streams, and for other Mermaid kinds, it stays code.
      const diagram = fence.closed && options.diagrams !== false && fence.language.toLowerCase() === 'mermaid' ? mermaidSvg(fence.code) : '';
      if (diagram) { add(start, i, `<div class="markdown__diagram" data-slot="markdown-diagram" tabindex="0">${diagram}</div>`); continue; }
      add(start, i, fenceHtml(fence)); continue;
    }
    if (!line.trim()) { flush(); i++; continue; }
    // A block formula: "$$ … $$" (one or more lines) or "\[ … \]"; an unclosed one stays text until it is closed.
    const math = options.math !== false && /^\s*(?:\$\$|\\\[)/.test(line) ? blockMathAt(lines, i) : null;
    if (math) { flush(); i = math.end; add(start, i, `<div class="markdown__math-block" data-slot="markdown-math-block">${texToMathml(math.tex, true)}</div>`); continue; }
    // Shell prompt lines ("$ npm test") stay code: a block of consecutive "$ " lines, prompt removed so Copy gives the command.
    if (/^\$ \S/.test(line) && !paragraph.length) {
      const commands = [];
      while (i < lines.length && /^\$ \S/.test(lines[i])) commands.push(lines[i++].slice(2));
      add(start, i, codeBlockHtml({ code: commands.join('\n'), language: 'sh', header: false, copy: options.copy !== false, numbers: false })); continue;
    }
    const heading = /^(#{1,6})\s+(.*?)\s*#*\s*$/.exec(line);
    if (heading) { flush(); const level = heading[1].length; add(start, i + 1, `<h${level}>${inline(heading[2])}</h${level}>`); i++; continue; }
    if (line.includes('|') && i + 1 < lines.length && TABLE_RULE.test(lines[i + 1]) && cells(line).length > 1) {
      flush(); const head = cells(line), align = cells(lines[i + 1]).map(cell => /^:-*:$/.test(cell) ? 'center' : /-:$/.test(cell) ? 'right' : ''), rows = []; i += 2;
      while (i < lines.length && lines[i].trim() && lines[i].includes('|')) rows.push(cells(lines[i++]));
      const cell = (tag, value, index) => `<${tag}${align[index] ? ` data-align="${align[index]}"` : ''}>${inline(value || '')}</${tag}>`;
      add(start, i, `<div data-slot="markdown-table" tabindex="0"><table><thead><tr>${head.map((value, index) => cell('th', value, index)).join('')}</tr></thead><tbody>${rows.map(row => `<tr>${head.map((_, index) => cell('td', row[index], index)).join('')}</tr>`).join('')}</tbody></table></div>`); continue;
    }
    if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(line)) { flush(); add(start, i + 1, '<hr>'); i++; continue; }
    if (/^\s*>/.test(line)) {
      flush(); const quote = [];
      while (i < lines.length && /^\s*>/.test(lines[i])) quote.push(lines[i++].replace(/^\s*>\s?/, ''));
      add(start, i, `<blockquote><p>${inline(quote.join('\n'))}</p></blockquote>`); continue;
    }
    const item = ITEM.exec(line);
    if (item) {
      flush(); const ordered = /\d/.test(item[2]), items = [];
      while (i < lines.length) {
        const next = ITEM.exec(lines[i]);
        const depth = next ? Math.min(2, Math.floor(next[1].replace(/\t/g, '  ').length / 2)) : 0;
        if (next && (/\d/.test(next[2]) === ordered || depth > 0)) {
          const task = /^\[([ xX])\]\s+(.*)$/.exec(next[3]), block = itemFence(lines, i);
          items.push({ depth, ordered: /\d/.test(next[2]), start: /\d/.test(next[2]) ? parseInt(next[2], 10) : 1, parts: [block ? { html: fenceHtml(block) } : task ? task[2] : next[3]], task: task ? (task[1] === ' ' ? 'open' : 'done') : '' });
          i = block ? block.end : i + 1;
          continue;
        }
        const indented = !next && items.length && /^\s{2,}\S/.test(lines[i]);
        if (!indented) break;
        const parts = items[items.length - 1].parts, block = readFence(lines, i);
        if (block) { parts.push({ html: fenceHtml(block) }); i = block.end; continue; }
        if (typeof parts[parts.length - 1] === 'string') parts[parts.length - 1] += `\n${lines[i].trim()}`;
        else parts.push(lines[i].trim());
        i++;
      }
      // Hard rule (maintainer, 2026-11-29): a lone "12. bis 23. Juli" is a sentence with a date, not a one-item list.
      if (ordered && items.length === 1 && !items[0].task && typeof items[0].parts[0] === 'string') { i = start; if (!paragraph.length) paragraphStart = i; paragraph.push(lines[i++]); continue; }
      add(start, i, listHtml(items, inline)); continue;
    }
    if (!paragraph.length) paragraphStart = i;
    paragraph.push(line); i++;
  }
  flush();
  return blocks;
}

// Where the last piece of text that is written on its own begins: a list item, a heading, a table cell, a quote, a paragraph.
const PIECE = /^\s*(?:(?:[-*+]|\d+[.)])\s+(?:\[[ xX]\]\s+)?|#{1,6}\s+|>\s?)/;
function lastPiece(text) {
  const lines = text.split('\n');
  let start = 0, at = 0;
  for (const [index, line] of lines.entries()) {
    const mark = PIECE.exec(line);
    if (!line.trim() || (index && /^\s*#{1,6}\s/.test(lines[index - 1]))) start = at;
    if (mark && !(/^\s*>/.test(line) && index && /^\s*>/.test(lines[index - 1]))) start = at + mark[0].length;
    if (/^\s*\|/.test(line)) start = at + line.search(/(?<!\\)\|(?!.*(?<!\\)\|)/) + 1;
    at += line.length + 1;
  }
  return start;
}

/**
 * Closes what a half-streamed answer left open, so it renders like the finished text:
 * an unclosed code fence, inline code, bold, italic or strike (also inside each other) in the last piece of text, and a
 * dangling "[text](" link. A mark that has just arrived and has nothing behind it yet waits unseen. Used while streaming.
 */
export function repairMarkdown(text) {
  const value = String(text || '');
  const lines = value.split('\n');
  for (let i = 0; i < lines.length;) {
    const fence = readFence(lines, i) || itemFence(lines, i);
    // An open fence renders to the end by itself; an opening line that is still arriving is left alone.
    if (fence ? !fence.closed : i === lines.length - 1 && /^\s*(?:(?:[-*+]|\d+[.)])\s+)?(?:```|~~~)/.test(lines[i])) return value;
    i = fence ? fence.end : i + 1;
  }
  const lastBreak = value.lastIndexOf('\n\n');
  const head = value.slice(0, lastBreak + 1);
  const tail = value.slice(lastBreak + 1).replace(/\[([^\]]*)\]\([^)\s]*$/, '$1').replace(/\[([^\]]*)$/, '$1');
  const from = lastPiece(tail);
  let piece = tail.slice(from), code = '';
  const open = [];
  for (let i = 0; i < piece.length;) {
    const solid = solidAt(piece, i, true);
    if (solid) {
      if (i + solid > piece.length) piece = piece.slice(0, i); // a lone "\" at the end: what it escapes comes next
      i += solid; continue;
    }
    // A block formula of several lines, or one that is still being written: no marks inside.
    if (piece.startsWith('$$', i)) { const end = piece.indexOf('$$', i + 2); if (end < 0) break; i = end + 2; continue; }
    if (piece[i] === '`') {
      const ticks = /^`+/.exec(piece.slice(i))[0].length;
      if (i + ticks === piece.length) piece = piece.slice(0, i); else code = '`';
      break;
    }
    if (!'*_~'.includes(piece[i])) { i++; continue; }
    const run = markRun(piece, i);
    if (i + run.size === piece.length) {
      // The last mark may be half of a longer one: it is taken away, and what is open is closed below.
      if (!(run.char === '_' && wordChar(piece[i - 1])) || open.some(mark => mark.char === '_')) piece = piece.slice(0, i);
      break;
    }
    applyRun(open, run);
    i += run.size;
  }
  const marks = open.reverse().map(mark => mark.char.repeat(mark.size)).join('');
  if (code || marks) piece = `${code ? piece : piece.trimEnd()}${code}${marks}`;
  return head + tail.slice(0, from) + piece;
}

/**
 * A note's front matter (`---` … `---` at the very top) as a YAML code block. As plain Markdown its closing `---` would turn
 * the last key into a heading. Text without front matter comes back unchanged.
 */
export function frontMatterAsCode(text) {
  const front = /^---\r?\n([\s\S]*?)\r?\n---[ \t]*(?:\r?\n|$)/.exec(text);
  return front ? `\`\`\`yaml\n${front[1]}\n\`\`\`\n\n${text.slice(front[0].length)}` : text;
}

const blockHtml = block => `<div class="markdown__block" data-slot="markdown-block">${block.html}</div>`;

/** The whole answer as an HTML string (template-string screens). Options as parseBlocks plus className. */
export function markdownHtml(text, options = {}) {
  return `<div class="markdown${options.className ? ` ${esc(options.className)}` : ''}" data-slot="markdown" data-markdown>${parseBlocks(text, options).map(blockHtml).join('')}</div>`;
}

// ------------------------------------------------------------------ behaviour

const PATH_RESET_MS = 1400;
async function copyPath(path) {
  const ok = await copyText(path.dataset.path);
  clearTimeout(path._timer);
  path.querySelector('[data-slot="markdown-path-ok"]')?.remove();
  path.insertAdjacentHTML('beforeend', `<span data-slot="markdown-path-ok">${ok ? svg('check', 14).replace('<svg ', '<svg class="markdown__path-check" ') : ''}<b>${ok ? t('Kopiert', 'Copied') : t('Nicht kopiert', 'Not copied')}</b></span>`);
  path.dataset.copied = String(ok);
  path._timer = setTimeout(() => { delete path.dataset.copied; path.querySelector('[data-slot="markdown-path-ok"]')?.remove(); }, PATH_RESET_MS);
  return ok;
}

/**
 * For a delegated click (or Enter / Space keydown) handler: copies a code block or a file path.
 * Returns true when the event was one of them. onCopy(kind 'code' | 'path', text, ok).
 */
export function handleMarkdownEvent(event, onCopy) {
  if (event.type === 'click' && handleCodeBlockClick(event, (code, ok) => onCopy?.('code', code, ok))) return true;
  const path = event.target.closest?.('[data-slot="markdown-path"]');
  if (!path) return false;
  if (event.type === 'keydown') { if (event.key !== 'Enter' && event.key !== ' ') return false; event.preventDefault(); }
  copyPath(path).then(ok => onCopy?.('path', path.dataset.path, ok));
  return true;
}

/** One click + keydown listener on `root` for every answer inside (also ones added later). Returns a cleanup. */
export function bindMarkdown(root, { onCopy } = {}) {
  const handler = event => handleMarkdownEvent(event, onCopy);
  root.addEventListener('click', handler);
  root.addEventListener('keydown', handler);
  return () => { root.removeEventListener('click', handler); root.removeEventListener('keydown', handler); };
}

const lessMotion = matchMedia('(prefers-reduced-motion: reduce)'); // one list for all calls, see core/orbi.js
const reduced = () => { const mode = document.documentElement.dataset.motion; return mode === 'reduce' || (mode !== 'allow' && lessMotion.matches); };

/**
 * A live answer. Options: text, streaming (repair + caret), caret ('block' | false), animated
 * (new blocks fade in while streaming, default true), onCopy, plus the parseBlocks options.
 * Returns { el, setText(text), append(chunk), setStreaming(on), text(), destroy }.
 * Only blocks whose source changed are re-rendered; the others keep their DOM nodes.
 */
export function createMarkdown(options = {}) {
  let text = String(options.text || ''), streaming = !!options.streaming, keys = [];
  const caret = options.caret ?? 'block', animated = options.animated !== false;
  const el = document.createElement('div');
  el.className = `markdown${options.className ? ` ${options.className}` : ''}`;
  el.dataset.slot = 'markdown';
  el.setAttribute('data-markdown', '');
  const placeCaret = () => {
    el.querySelector(':scope [data-slot="markdown-caret"]')?.remove();
    if (!streaming || !caret) return;
    let host = el.lastElementChild?.lastElementChild || el.lastElementChild || el;
    // Into lists and quotes only through their block children (a nested list, its item, a paragraph): a list item that ends with
    // bold text, a link or a formula keeps the caret after it, not inside it.
    while (['UL', 'OL', 'BLOCKQUOTE', 'LI'].includes(host.tagName) && ['UL', 'OL', 'LI', 'P', 'BLOCKQUOTE'].includes(host.lastElementChild?.tagName)) host = host.lastElementChild;
    if (host.matches('.code-block, [data-slot="markdown-table"], hr, .markdown__diagram, .markdown__math-block')) host = host.closest('.markdown__block') || el;
    // Never inside SVG or MathML: there the caret would be a foreign element and not show.
    const foreign = host.closest('svg, math');
    if (foreign) host = foreign.parentElement || el;
    host.insertAdjacentHTML('beforeend', '<span data-slot="markdown-caret" aria-hidden="true"></span>');
  };
  const render = () => {
    const blocks = parseBlocks(streaming ? repairMarkdown(text) : text, options);
    const nodes = [...el.children].filter(node => node.classList.contains('markdown__block'));
    blocks.forEach((block, index) => {
      if (keys[index] === block.src && nodes[index]) return;
      const holder = document.createElement('div');
      holder.innerHTML = blockHtml(block);
      const node = holder.firstElementChild;
      if (nodes[index]) nodes[index].replaceWith(node);
      else {
        el.append(node);
        if (streaming && animated && !reduced()) { node.dataset.entering = 'true'; node.addEventListener('animationend', () => delete node.dataset.entering, { once: true }); }
      }
    });
    nodes.slice(blocks.length).forEach(node => node.remove());
    keys = blocks.map(block => block.src);
    if (streaming) el.dataset.streaming = 'true'; else delete el.dataset.streaming;
    el.setAttribute('aria-busy', String(streaming));
    placeCaret();
  };
  render();
  const unbind = bindMarkdown(el, { onCopy: options.onCopy });
  return {
    el,
    text: () => text,
    setText(next) { text = String(next || ''); render(); },
    append(chunk) { text += String(chunk || ''); render(); },
    setStreaming(on) { if (streaming === !!on) return; streaming = !!on; render(); },
    destroy() { unbind(); el.remove(); },
  };
}

// What plainPreview takes off the start of a line, with and without list numbers.
const MARKER = /^\s{0,3}(?:#{1,6}\s+|>\s?|[-*+]\s+)/gm, NUMBERED_MARKER = /^\s{0,3}(?:#{1,6}\s+|>\s?|[-*+]\s+|\d+[.)]\s+)/gm;
/**
 * Markdown as one plain line, for a list preview: no heading marks, emphasis, code ticks, list markers, quotes or link syntax.
 * A number at the start of a line goes only when the text counts from "1.": else it is likely a date ("31. Dezember").
 */
export function plainPreview(text) {
  const value = mathAsText(String(text ?? ''));
  return value
    .replace(/```[^\n]*\n?/g, ' ')
    .replace(ANY_LINK, '$1')
    .replace(/^\s{0,3}1[.)]\s+/m.test(value) ? NUMBERED_MARKER : MARKER, '')
    .replace(/(\*\*|__|~~)(.+?)\1/g, '$2')
    .replace(/(^|[\s(])[*_]([^*_\n]+)[*_](?=[\s).,:;!?]|$)/g, '$1$2')
    .replace(/`([^`]*)`/g, '$1')
    .replace(/\s+/g, ' ')
    .trim();
}
