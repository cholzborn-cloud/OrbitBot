// Flowcharts: a ```mermaid block with "flowchart" or "graph" (LR, RL, TD, TB, BT) is drawn as an SVG with rounded
// boxes and fine curved arrows. No Mermaid library (ADR 3): a small parser for nodes and edges and a layered layout. Subgraphs,
// styles and clicks are left out; any other Mermaid kind (sequenceDiagram, pie, …) stays a code block (mermaidSvg returns '').
// The SVG carries only classes and geometry (the app's CSP blocks style attributes); colours come from markdown.css tokens.
import { esc } from './ui.js';
import { t } from './i18n.js';

const HEADER = /^(?:flowchart|graph)(?:\s+(LR|RL|TD|TB|BT))?\s*;?\s*$/i;
const SKIP = /^(?:subgraph\b|end\b|style\b|classDef\b|class\b|click\b|linkStyle\b|direction\b|accTitle\b|accDescr\b|%%)/;
// Shapes: opening mark → [closing mark, shape].
const SHAPES = [
  ['(((', ')))', 'circle'], ['((', '))', 'circle'], ['([', '])', 'stadium'], ['[[', ']]', 'rect'], ['[(', ')]', 'rect'],
  ['{{', '}}', 'hexagon'], ['[/', '/]', 'rect'], ['[\\', '\\]', 'rect'], ['[/', '\\]', 'rect'], ['[\\', '/]', 'rect'],
  ['[', ']', 'rect'], ['(', ')', 'round'], ['{', '}', 'diamond'], ['>', ']', 'rect'],
];
// A node id; no "-" in it, so "A-->B" is two nodes and an edge.
const ID = /^[\p{L}\p{N}_]+/u;
// An edge: "-->", "---", "-.->", "==>", "--x", "<-->", with "|label|" after it, or "-- label -->" around the label.
// "--o"/"--x" is a circle or cross end ("A --oB" too, as in Mermaid), unless a closing arrow follows: "A --oben--> B" is a label.
const END_MARK = '(?![\\w][^\\n]*?(?:-{2,}>|-{3,}|\\.+->|\\.+-|={2,}>|={3,}))';
const EDGE = new RegExp(`^(<?)(-{2,}>|-{3,}|-\\.+->|-\\.+-|={2,}>|={3,}|--[xo]${END_MARK}|==[xo]${END_MARK}|~~~)(?:\\s*\\|([^|]*)\\|)?`);
const LABELED = /^(<?)(--|==|-\.)\s+([^\n]*?)\s+(-{2,}>|-{3,}|\.+->|\.+-|={2,}>|={3,}|--[xo]|==[xo])/;
// "A --text--> B": the label right after the opening mark, without spaces. It starts with no mark character, so "-->", "---"
// and "-.->" are never read as a label.
const TIGHT = /^(<?)(--|==|-\.)([^\s>.=|-][^\n]*?)\s*(-{2,}>|-{3,}|\.+->|\.+-|={2,}>|={3,})/;
const MAX_NODES = 80, MAX_EDGES = 160;

const FONT = 14, LINE = 20, PAD_X = 16, PAD_Y = 10, NODE_GAP = 34, RANK_GAP = 56, MARGIN = 2;

const label = raw => {
  let text = String(raw ?? '').trim();
  if (/^".*"$/s.test(text)) text = text.slice(1, -1);
  return text.replace(/<br\s*\/?>/gi, '\n').replace(/#quot;/g, '"').replace(/#amp;/g, '&').replace(/`/g, '').trim();
};

const OPENERS = '([{', CLOSERS = ')]}';
/**
 * Where the shape's closing mark stands in rest (from index start), or -1. A "quoted" label is skipped whole, so brackets in it are
 * text; outside quotes a bracket that closes before the mark ends the search (Mermaid rejects "A(Start (jetzt))" too).
 */
function closeAt(rest, start, close) {
  let i = start;
  while (rest[i] === ' ') i++;
  if (rest[i] === '"') {
    const end = rest.indexOf('"', i + 1);
    if (end < 0) return -1;
    i = end + 1;
    while (rest[i] === ' ') i++;
    return rest.startsWith(close, i) ? i : -1;
  }
  for (; i < rest.length; i++) {
    if (rest.startsWith(close, i)) return i;
    if (rest[i] === '"' || OPENERS.includes(rest[i]) || CLOSERS.includes(rest[i])) return -1;
  }
  return -1;
}

/**
 * The statements of one line: split at ";", but not inside a "quoted" label, a [bracket] label or an |edge label|, and not at
 * the end of an entity like "#quot;" or "#35;" in the text of an edge ("A -- say #quot;hi#quot; --> B", "A -- ratio: #35;1 --> B").
 * An entity is only text: a colour right after a colon ("fill:#123;") and every style statement (style, classDef, class,
 * linkStyle; "color: #456;" too) still end at ";". A comment ("%%") and a one-line title or description ("accTitle: …",
 * "accDescr: …") run to the end of the line, as in Mermaid: a ";" in them splits nothing.
 * A "|" only marks an edge label outside brackets: "A[a|b]" is one label with a bar in it.
 */
const ENTITY_END = /(?<!:)#(?:quot|amp|lt|gt|nbsp|apos|\d+)$/i;
const STYLE = /^(?:style|classDef|class|linkStyle)\b/;
const WHOLE_LINE = /^(?:%%|accTitle\s*:|accDescr\s*:)/;
function statements(line) {
  if (WHOLE_LINE.test(line.trim())) return [line];
  const out = [];
  let start = 0, quote = false, pipe = false, depth = 0;
  for (let i = 0; i < line.length; i++) {
    const char = line[i];
    if (char === '"') quote = !quote;
    else if (quote) continue;
    else if (char === '|' && !depth) pipe = !pipe;
    else if (pipe) continue;
    else if (OPENERS.includes(char)) depth++;
    else if (CLOSERS.includes(char)) depth = Math.max(0, depth - 1);
    else if (char === ';' && !depth && (STYLE.test(line.slice(start, i).trim()) || !ENTITY_END.test(line.slice(start, i)))) {
      out.push(line.slice(start, i));
      start = i + 1;
    }
  }
  out.push(line.slice(start));
  return out;
}

/**
 * The flowchart in a Mermaid source: { direction, nodes: [{ id, text, shape }], edges: [{ from, to, text, arrow, line }] }, or null.
 * A statement this parser cannot read to its end makes the whole chart null, so the block stays code the user can read and copy
 * instead of a drawing with boxes or arrows missing.
 */
export function parseFlowchart(source) {
  const lines = String(source ?? '').replace(/\r\n?/g, '\n').split('\n').map(line => line.trim()).filter(Boolean);
  const header = HEADER.exec(lines[0] || '');
  if (!header) return null;
  const direction = (header[1] || 'TD').toUpperCase().replace('TB', 'TD');
  const nodes = new Map(), edges = [];
  const node = (id, text, shape) => {
    const known = nodes.get(id);
    if (known) { if (text !== undefined) { known.text = text; known.shape = shape; } return known; }
    const created = { id, text: text ?? id, shape: shape || 'rect' };
    nodes.set(id, created);
    return created;
  };
  // "accDescr { … }" over several lines is a description for screen readers, not part of the chart.
  let description = false;
  const body = lines.slice(1).filter(line => {
    if (description) { description = !line.includes('}'); return false; }
    if (/^accDescr\s*\{/.test(line)) { description = !line.includes('}'); return false; }
    return true;
  });
  for (const statement of body.flatMap(statements)) {
    let rest = statement.trim();
    if (!rest || SKIP.test(rest)) continue;
    // One group of nodes ("A & B"), then edges and groups in turn.
    const group = () => {
      const ids = [];
      for (;;) {
        rest = rest.trimStart();
        const id = ID.exec(rest);
        if (!id) return ids;
        rest = rest.slice(id[0].length);
        let text, shape;
        // Several shapes share an opening mark ("[/x/]", "[/x\\]", "[x]"): the first whose closing mark is found wins.
        const marks = SHAPES.filter(([open]) => rest.startsWith(open));
        if (marks.length) {
          const found = marks.map(([open, close, kind]) => ({ open, close, kind, end: closeAt(rest, open.length, close) })).find(mark => mark.end >= 0);
          if (!found) return null;
          text = label(rest.slice(found.open.length, found.end)); shape = found.kind;
          rest = rest.slice(found.end + found.close.length);
        }
        rest = rest.replace(/^:::[\w-]+/, '');
        ids.push(node(id[0], text, shape).id);
        const and = /^\s*&\s*/.exec(rest);
        if (!and) return ids;
        rest = rest.slice(and[0].length);
      }
    };
    let from = group();
    if (!from?.length) return null;
    for (;;) {
      rest = rest.trimStart();
      if (!rest) break;
      // "-- label -->" first, then a plain arrow, then "--label-->".
      const spaced = LABELED.exec(rest), plain = spaced ? null : EDGE.exec(rest), labeled = spaced || (plain ? null : TIGHT.exec(rest));
      const match = labeled || plain;
      if (!match) return null;
      const op = labeled ? labeled[2] + labeled[4] : plain[2];
      const text = label(labeled ? labeled[3] : plain[3] || '');
      rest = rest.slice(match[0].length);
      const to = group();
      if (!to?.length) return null;
      const arrow = /[>xo]$/.test(op) ? 'end' : 'none', both = !!match[1] && arrow === 'end';
      const line = op.includes('.') ? 'dotted' : op.includes('=') ? 'thick' : op === '~~~' ? 'hidden' : 'solid';
      for (const a of from) for (const b of to) edges.push({ from: a, to: b, text, arrow: both ? 'both' : arrow, line });
      from = to;
    }
  }
  if (!nodes.size || nodes.size > MAX_NODES || edges.length > MAX_EDGES) return null;
  return { direction, nodes: [...nodes.values()], edges };
}

// Text width without the DOM (deterministic, also in tests): average widths of the app's sans font at 14 px.
const charWidth = char => /[iljI.,:;'|!]/.test(char) ? 4 : /[mwMW@]/.test(char) ? 12 : /[A-Z]/.test(char) ? 9.5 : /[\p{Emoji_Presentation}]/u.test(char) ? 18 : /[　-￿]/.test(char) ? 14 : 7.8;
const textWidth = text => [...text].reduce((sum, char) => sum + charWidth(char), 0);

/** Layered layout: ranks by longest path (back edges of a cycle ignored), order in a rank by the average place of its neighbours. */
function layout(chart) {
  const { nodes, edges } = chart, index = new Map(nodes.map((n, k) => [n.id, k]));
  const out = nodes.map(() => []), incoming = nodes.map(() => []);
  // Back edges: found by a depth-first walk in the written order.
  const state = nodes.map(() => 0), back = new Set();
  const visit = k => {
    state[k] = 1;
    for (const [e, edge] of edges.entries()) {
      if (index.get(edge.from) !== k) continue;
      const to = index.get(edge.to);
      if (state[to] === 1 || to === k) back.add(e);
      else if (state[to] === 0) visit(to);
    }
    state[k] = 2;
  };
  nodes.forEach((_, k) => { if (!state[k]) visit(k); });
  edges.forEach((edge, e) => {
    if (back.has(e)) return;
    out[index.get(edge.from)].push(index.get(edge.to)); incoming[index.get(edge.to)].push(index.get(edge.from));
  });
  const rank = nodes.map(() => 0), order = [], seen = nodes.map(() => false);
  const topo = k => { if (seen[k]) return; seen[k] = true; incoming[k].forEach(topo); order.push(k); };
  nodes.forEach((_, k) => topo(k));
  for (const k of order) for (const p of incoming[k]) rank[k] = Math.max(rank[k], rank[p] + 1);
  const layers = [];
  nodes.forEach((_, k) => { layers[rank[k]] ||= []; layers[rank[k]].push(k); });
  const place = new Map();
  const renumber = () => layers.forEach(layer => layer.forEach((k, p) => place.set(k, p)));
  renumber();
  const center = (k, neighbours) => neighbours.length ? neighbours.reduce((sum, n) => sum + place.get(n), 0) / neighbours.length : place.get(k);
  for (let sweep = 0; sweep < 4; sweep++) {
    const down = sweep % 2 === 0;
    const sequence = down ? layers.slice(1) : layers.slice(0, -1).reverse();
    for (const layer of sequence) {
      const key = new Map(layer.map(k => [k, center(k, down ? incoming[k] : out[k])]));
      layer.sort((a, b) => key.get(a) - key.get(b) || place.get(a) - place.get(b));
      renumber();
    }
  }
  const horizontal = chart.direction === 'LR' || chart.direction === 'RL';
  const box = nodes.map(n => {
    const lines = n.text.split('\n');
    let width = Math.max(...lines.map(textWidth)) + PAD_X * 2, height = lines.length * LINE + PAD_Y * 2;
    if (n.shape === 'circle') width = height = Math.max(width, height);
    if (n.shape === 'diamond') { width += height * 0.6; height += 16; }
    if (n.shape === 'hexagon') width += 16;
    return { width: Math.ceil(width), height, lines };
  });
  // Main axis: one column (LR) or row (TD) per rank. Cross axis: the nodes of a rank stacked and centred on the widest rank.
  const along = k => horizontal ? box[k].width : box[k].height, across = k => horizontal ? box[k].height : box[k].width;
  const gap = horizontal ? NODE_GAP : NODE_GAP * 0.7;
  const rankSize = layers.map(layer => Math.max(...layer.map(along)));
  const layerSpan = layers.map(layer => layer.reduce((sum, k) => sum + across(k), 0) + gap * (layer.length - 1));
  const span = Math.max(...layerSpan);
  const pos = nodes.map(() => ({ x: 0, y: 0 }));
  let main = MARGIN;
  layers.forEach((layer, r) => {
    let cross = MARGIN + (span - layerSpan[r]) / 2;
    for (const k of layer) {
      // Left to right the boxes of a column start at one line, so the arrows into them end together; top down they are centred.
      const m = horizontal ? main : main + (rankSize[r] - along(k)) / 2;
      pos[k] = horizontal ? { x: m, y: cross } : { x: cross, y: m };
      cross += across(k) + gap;
    }
    main += rankSize[r] + RANK_GAP;
  });
  let width = (horizontal ? main - RANK_GAP : span) + MARGIN, height = (horizontal ? span : main - RANK_GAP) + MARGIN;
  if (!horizontal) width += MARGIN; else height += MARGIN;
  // RL and BT are LR and TD mirrored.
  if (chart.direction === 'RL') pos.forEach((p, k) => { p.x = width - p.x - box[k].width; });
  if (chart.direction === 'BT') pos.forEach((p, k) => { p.y = height - p.y - box[k].height; });
  return { pos, box, index, width: Math.ceil(width), height: Math.ceil(height), horizontal };
}

const round = value => Math.round(value * 10) / 10;

function shapeSvg(shape, x, y, w, h) {
  if (shape === 'diamond') return `<path class="markdown__diagram-node" d="M${round(x + w / 2)} ${y}L${round(x + w)} ${round(y + h / 2)}L${round(x + w / 2)} ${round(y + h)}L${x} ${round(y + h / 2)}Z"/>`;
  if (shape === 'hexagon') return `<path class="markdown__diagram-node" d="M${x + 10} ${y}H${round(x + w - 10)}L${round(x + w)} ${round(y + h / 2)}L${round(x + w - 10)} ${round(y + h)}H${x + 10}L${x} ${round(y + h / 2)}Z"/>`;
  if (shape === 'circle') return `<circle class="markdown__diagram-node" cx="${round(x + w / 2)}" cy="${round(y + h / 2)}" r="${round(w / 2)}"/>`;
  const radius = shape === 'stadium' ? h / 2 : shape === 'round' ? 12 : 6;
  return `<rect class="markdown__diagram-node" x="${round(x)}" y="${round(y)}" width="${w}" height="${h}" rx="${round(radius)}"/>`;
}

// A small filled arrowhead at (x, y) pointing along (dx, dy).
function headSvg(x, y, dx, dy) {
  const length = Math.hypot(dx, dy) || 1, ux = dx / length, uy = dy / length, size = 7, half = 3.5;
  const bx = x - ux * size, by = y - uy * size;
  return `<path class="markdown__diagram-head" d="M${round(x)} ${round(y)}L${round(bx - uy * half)} ${round(by + ux * half)}L${round(bx + uy * half)} ${round(by - ux * half)}Z"/>`;
}

/** The SVG markup for a ```mermaid flowchart, or '' when the source is not one this drawer knows. */
export function mermaidSvg(source) {
  const chart = parseFlowchart(source);
  if (!chart) return '';
  const { pos, box, index, width, height, horizontal } = layout(chart);
  const edges = chart.edges.map(edge => {
    if (edge.line === 'hidden') return '';
    const a = index.get(edge.from), b = index.get(edge.to);
    const pa = pos[a], pb = pos[b], ba = box[a], bb = box[b];
    // From the side of the source that faces the target to the facing side of the target; the curve leaves and arrives straight.
    let x1, y1, x2, y2, c1x, c1y, c2x, c2y;
    if (horizontal) {
      const right = pb.x + bb.width / 2 >= pa.x + ba.width / 2;
      x1 = right ? pa.x + ba.width : pa.x; y1 = pa.y + ba.height / 2;
      x2 = right ? pb.x : pb.x + bb.width; y2 = pb.y + bb.height / 2;
      if (a === b) { x2 = x1; y2 = y1 + 0.1; }
      const bend = Math.max(24, Math.abs(x2 - x1) / 2) * (right ? 1 : -1);
      c1x = x1 + bend; c1y = y1; c2x = x2 - bend; c2y = y2;
    } else {
      const down = (pb.y + bb.height / 2 >= pa.y + ba.height / 2);
      x1 = pa.x + ba.width / 2; y1 = down ? pa.y + ba.height : pa.y;
      x2 = pb.x + bb.width / 2; y2 = down ? pb.y : pb.y + bb.height;
      if (a === b) { x2 = x1 + 0.1; y2 = y1; }
      const bend = Math.max(20, Math.abs(y2 - y1) / 2) * (down ? 1 : -1);
      c1x = x1; c1y = y1 + bend; c2x = x2; c2y = y2 - bend;
    }
    const kind = edge.line === 'dotted' ? ' markdown__diagram-edge--dotted' : edge.line === 'thick' ? ' markdown__diagram-edge--thick' : '';
    let html = `<path class="markdown__diagram-edge${kind}" d="M${round(x1)} ${round(y1)}C${round(c1x)} ${round(c1y)} ${round(c2x)} ${round(c2y)} ${round(x2)} ${round(y2)}"${edge.line === 'dotted' ? ' stroke-dasharray="3 3"' : ''}/>`;
    if (edge.arrow !== 'none') html += headSvg(x2, y2, x2 - c2x, y2 - c2y);
    if (edge.arrow === 'both') html += headSvg(x1, y1, x1 - c1x, y1 - c1y);
    if (edge.text) {
      // The label sits on the middle of the curve, on a patch of the bubble colour so the line does not run through it.
      const mx = (x1 + 3 * c1x + 3 * c2x + x2) / 8, my = (y1 + 3 * c1y + 3 * c2y + y2) / 8;
      const lines = edge.text.split('\n'), w = Math.max(...lines.map(textWidth)) + 8, h = lines.length * 16 + 4;
      html += `<rect class="markdown__diagram-label-bg" x="${round(mx - w / 2)}" y="${round(my - h / 2)}" width="${round(w)}" height="${h}" rx="4"/>`;
      html += `<text class="markdown__diagram-label" x="${round(mx)}" y="${round(my - h / 2 + 2)}" text-anchor="middle">${lines.map((line, k) => `<tspan x="${round(mx)}" dy="${k ? 16 : 13}">${esc(line)}</tspan>`).join('')}</text>`;
    }
    return html;
  }).join('');
  const nodes = chart.nodes.map((n, k) => {
    const { x, y } = pos[k], { width: w, height: h, lines } = box[k];
    const top = y + h / 2 - (lines.length * LINE) / 2;
    const text = lines.map((line, j) => `<tspan x="${round(x + w / 2)}" y="${round(top + j * LINE + LINE / 2 + FONT * 0.35)}">${esc(line)}</tspan>`).join('');
    return `<g class="markdown__diagram-box">${shapeSvg(n.shape, x, y, w, h)}<text class="markdown__diagram-text" text-anchor="middle">${text}</text></g>`;
  }).join('');
  const names = chart.nodes.map(n => n.text.replace(/\n/g, ' ')).join(', ');
  return `<svg class="markdown__diagram-svg" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} ${height}" width="${width}" height="${height}" role="img" aria-label="${esc(`${t('Diagramm', 'Diagram')}: ${names}`)}">${edges}${nodes}</svg>`;
}
