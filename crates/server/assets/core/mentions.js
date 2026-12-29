import { esc } from './ui.js';

// Only an explicit "@Name" (Orbi or plugin) becomes the pill. A plain word is never a pill, even if it equals an Orbi's name
// ("dein Brain" with an Orbi called Brain stays text).
// Only text nodes outside code, links and existing pills are touched. SVG (diagrams, icons) and MathML (formulas) are foreign
// content: an HTML pill inside them would break the markup when it is parsed again, so an "@Name" there stays text.
const SKIP = 'code, pre, a, button, .chat-brand, .code-block, .chat-source, svg, math';
const regexEscape = value => value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

/** `botPill(bot)` returns the pill's HTML for an Orbi; a plugin gets a plain pill without a figure. */
export function pillify(html, { bots = [], plugins = [], botPill }) {
  bots = bots.filter(bot => bot.name); plugins = plugins.filter(plugin => plugin.name);
  if (!html.includes('@')) return html;
  // The text is matched escaped (esc(node.data)), so the names are too: "Tom & Co" stands there as "Tom &amp; Co".
  const alt = list => list.map(item => regexEscape(esc(item.name))).sort((a, b) => b.length - a.length).join('|');
  const all = alt([...bots, ...plugins]);
  if (!all) return html;
  const edge = '(?<![\\p{L}\\p{N}_@-])', after = '(?![\\p{L}\\p{N}_-]|\\.[\\p{L}\\p{N}])'; // "@schule.de" is an address
  const pattern = new RegExp(`${edge}@(${all})${after}`, 'giu');
  const root = document.createElement('template'); root.innerHTML = html;
  const walker = document.createTreeWalker(root.content, NodeFilter.SHOW_TEXT), nodes = [];
  for (let node = walker.nextNode(); node; node = walker.nextNode()) if (!node.parentElement?.closest(SKIP)) nodes.push(node);
  for (const node of nodes) {
    let changed = false;
    const replaced = esc(node.data).replace(pattern, (match, name) => {
      const same = item => esc(item.name).toLowerCase() === name.toLowerCase();
      const bot = bots.find(same);
      const plugin = !bot && plugins.find(same);
      if (!bot && !plugin) return match;
      changed = true;
      return bot ? botPill(bot) : `<span class="chat-brand"><span>${esc(plugin.name)}</span></span>`;
    });
    if (!changed) continue;
    const holder = document.createElement('template'); holder.innerHTML = replaced;
    node.replaceWith(holder.content);
  }
  return root.innerHTML;
}

/** In the asker's sentence before a handoff ("Das geb ich an Bea weiter.") the asked Orbi's name is the inline mention,
 *  even when the Orbi wrote it without "@". Only here and only the first time each asked name stands as a whole word; elsewhere a plain
 *  word never becomes a mention (pillify). */
export function namesAsMentions(text, names) {
  let out = String(text || '');
  for (const name of [...new Set(names)].sort((a, b) => b.length - a.length)) {
    const quoted = name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    if (!name || new RegExp(`@${quoted}(?![\\p{L}\\p{N}_-])`, 'iu').test(out)) continue;
    out = out.replace(new RegExp(`(?<![\\p{L}\\p{N}_@-])${quoted}(?![\\p{L}\\p{N}_-])`, 'u'), match => `@${match}`);
  }
  return out;
}
