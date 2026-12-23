// The gallery draws no cards of its own any more: neu.js puts every card of neu-flows.js into a message of the
// real app (chat.js), which draws it with core/blocks.js, so gallery and app look the same. This file only turns
// the flow data into the stored card shape. No imports, so Vitest can load it too.
/** One flow card (neu-flows.js) → the stored card of the app: { kind: 'block', v: 1, type, rev, ...data } or a status line.
 *  Stand-in pictures (SVG data URLs) become attachments of the scenario; the app draws only attachment pictures. */
export function blockCard(w, art) {
  if (w.type === 'line') return { kind: 'line', icon: w.icon, title: w.title, text: w.text };
  const { type, step, tab, pick, open, page, ...data } = w;
  const view = Object.fromEntries(Object.entries({ step, tab, pick, open, page }).filter(([, v]) => v != null));
  const swap = value => {
    if (typeof value === 'string' && value.startsWith('data:image/')) {
      const id = `art-${Object.keys(art).length}`; art[id] = value; return `attachment:${id}`;
    }
    if (Array.isArray(value)) return value.map(swap);
    if (value && typeof value === 'object') return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, swap(v)]));
    return value;
  };
  return { kind: 'block', v: 1, rev: 1, type, ...swap(data), ...(Object.keys(view).length ? { view } : {}) };
}
