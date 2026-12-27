// The rows of the chat: a redraw builds only what changed. chat.js works out the HTML of every row from the messages, as
// before; a row whose HTML is the same as last time keeps its elements, and with them marked text, focus, what is typed,
// a table scrolled sideways, a playing video and the place of a screen reader.
//   part = 'HTML'                          a card, a day, a system line: one row
//   part = { shell: 'class', items: [HTML], same }   a run of bubbles: its wrapper stays when a bubble comes in or changes

/** The mark on a run or card of the Orbi that belongs to the same request as the block right above it: the CSS sets them
 *  close together. It says nothing about the row itself, so a row that gains or loses it keeps its elements. */
const SAME = 'data-same-request', MARKED = `<div ${SAME} `;
export const sameRequest = (html, same) => (same && html.startsWith('<div class="chat-run from-bot') ? MARKED + html.slice(5) : html);
/** Whose answer a message is part of: the Orbi and its request. Without a number (an old card) the message is on its own. */
export const answerOf = (message, sender) => `${sender}:${message.requestId ?? `m${message.id}`}`;

/** How old an entry is only sets its animation going: a row is not new because time went by. The quote belongs to it, so
 *  no text of a message can look like it (esc() writes &quot;). */
const AGE = /(?: chat-(?:entry|live)-in)?(?: is-new)?"(?: data-(?:entry|new)-age="\d+")+/g;
const MOVING = ['chat-entry-in', 'chat-live-in', 'is-new'];
const isSame = part => (typeof part === 'string' ? part.startsWith(MARKED) : part.same === true);
const mark = (row, part) => { if (row.nodes[0]?.nodeType === 1) row.nodes[0].toggleAttribute(SAME, isSame(part)); };
const bare = html => (html.startsWith(MARKED) ? `<div ${html.slice(MARKED.length)}` : html);
const plain = html => (html.includes('-age="') ? bare(html).replace(AGE, '"') : bare(html));
const keyOf = part => (typeof part === 'string' ? plain(part) : `${part.shell}\n${part.items.map(plain).join('\n')}`);

const drawn = new WeakMap(); // column -> its rows: { key, nodes, moving, shell, kids }
const stale = new WeakSet(); // elements changed by hand, with everything around them

/** `el` no longer looks like the HTML it was drawn from (a button turned off, a picture that did not load): the next draw
 *  builds its row anew. */
export function redrawRow(el) { for (let node = el; node && !drawn.has(node); node = node.parentElement) stale.add(node); }

function build(part) {
  if (typeof part !== 'string') {
    const box = document.createElement('div'), kids = part.items.map(build);
    box.className = part.shell;
    box.toggleAttribute(SAME, isSame(part));
    box.append(...kids.flatMap(kid => kid.nodes));
    return { key: keyOf(part), nodes: [box], shell: part.shell, kids };
  }
  const template = document.createElement('template');
  template.innerHTML = part;
  return { key: plain(part), nodes: [...template.content.childNodes], moving: part.includes('-age="') };
}
/** The entry of a kept row is over: its marks go, or it would play again when the chat is hidden and shown. */
function settle(row, part) {
  if (row.kids) row.kids.forEach((kid, i) => { settle(kid, part.items[i]); });
  else if (row.moving && !part.includes('-age="')) {
    row.moving = false;
    for (const node of row.nodes) if (node.nodeType === 1) for (const el of [node, ...node.querySelectorAll('.chat-entry-in, .chat-live-in, .is-new')]) el.classList.remove(...MOVING);
  }
}

function sync(parent, old, parts, out) {
  const own = row => row.nodes[0]?.parentNode === parent, free = new Map(), kept = new Set();
  for (const row of old) if (own(row) && !row.nodes.some(node => stale.has(node))) { if (free.has(row.key)) free.get(row.key).push(row); else free.set(row.key, [row]); }
  const next = parts.map(part => {
    const row = free.get(keyOf(part))?.shift();
    if (row) { kept.add(row); settle(row, part); mark(row, part); }
    return row;
  });
  // A run that is not the same any more goes on in the wrapper that already shows one of its bubbles.
  const runs = new Map();
  for (const row of old) if (row.kids && !kept.has(row) && own(row)) for (const kid of row.kids) if (kid.key.includes('data-message-id')) runs.set(kid.key, row);
  parts.forEach((part, i) => {
    if (next[i]) return;
    const row = typeof part !== 'string' && part.items.map(item => runs.get(plain(item))).find(run => run && !kept.has(run) && run.shell === part.shell);
    if (!row) { next[i] = build(part); out.added.push(...next[i].nodes); return; }
    kept.add(row); stale.delete(row.nodes[0]);
    row.kids = sync(row.nodes[0], row.kids, part.items, out);
    row.key = keyOf(part);
    mark(row, part);
    next[i] = row;
  });
  for (const row of old) if (!kept.has(row)) for (const node of row.nodes) { out.removed.push(node); if (node.parentNode === parent) node.remove(); }
  // What stayed is in order already, so nothing of it is moved: an element that moves loses its focus and its scroll.
  let at = parent.firstChild;
  for (const row of next) for (const node of row.nodes) { if (node === at) at = at.nextSibling; else parent.insertBefore(node, at); }
  return next;
}

/** Shows `parts` in `column`. `anew`: another chat, nothing is kept. Returns the elements that came in and the ones that went. */
export function drawRows(column, parts, anew = false) {
  let old = drawn.get(column) || [];
  const out = { added: [], removed: [] };
  // The first draw, or something else wrote into the column meanwhile (the page that says the server is not reachable).
  if (anew || !old.length || old[0].nodes[0]?.parentNode !== column) { old = []; column.replaceChildren(); }
  drawn.set(column, sync(column, old, parts, out));
  const elements = list => list.filter(node => node.nodeType === 1);
  return { added: elements(out.added), removed: elements(out.removed) };
}
