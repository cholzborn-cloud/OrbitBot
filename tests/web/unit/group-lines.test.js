import { describe, expect, it } from 'vitest';

// The lines of a group chat (D15): a handoff row is a line, the routing line opens to the texts of the members without the voice.
const NAMES = { ava: 'Ava', bea: 'Bea', cy: 'Cy' };
const ctx = { group: true, nameOf: id => NAMES[id], botOf: id => (NAMES[id] ? { id, name: NAMES[id] } : null), orb: bot => `<i class="orb" data-orb="${bot.id}"></i>`, fileHtml: file => `<a class="file">${file.name}</a>` };
const load = () => import('../../../crates/server/assets/handoff-line.js');
const html = markup => { const box = document.createElement('div'); box.innerHTML = markup; return box; };

const bubble = (id, sender, extra = {}) => ({ id, sender, text: `Text ${id}`, kind: null, ...extra });
const member = (id, sender, requestId, extra = {}) => ({ id, sender, text: `Member ${id}`, kind: null, msgKind: 'member', requestId, ...extra });
const route = (id, requestId, text = 'Ava übernimmt, Bea und Cy haben mitgedacht') => ({ id, sender: null, text, kind: 'route', requestId });
const handoff = (id, extra = {}) => ({ id, rootId: id, fromBot: 'ava', toBot: 'bea', say: 'Zahlen prüfen', brief: 'Bitte prüfen.', reply: null, state: 'working', reason: null, createdAt: 1, finishedAt: null, ...extra });
const handoffRow = (id, h) => ({ id, sender: h?.fromBot ?? 'ava', text: 'Bitte prüfen.', kind: 'handoff', delegationId: h?.id, handoff: h });

describe('groupChatItems', () => {
  it('hides the member lines and folds them into the routing line of their request', async () => {
    const { groupChatItems } = await load();
    const items = groupChatItems([
      { id: 1, sender: null, text: 'Was meint ihr?' }, bubble(2, 'ava'), member(3, 'bea', 1), member(4, 'cy', 1), route(5, 1), member(6, 'bea', 9),
    ]);
    expect(items.map(item => item.kind)).toEqual(['message', 'message', 'route']);
    const line = items[2];
    expect(line.members.map(m => m.id)).toEqual([3, 4]);
    expect(line.key).toBe('route-5');
  });

  it('turns a handoff row into a line, with or without its handoff', async () => {
    const { groupChatItems } = await load();
    const [withHandoff, legacy] = groupChatItems([handoffRow(1, handoff(7)), handoffRow(2, undefined)]);
    expect(withHandoff).toMatchObject({ kind: 'line', role: 'sent', key: '1' });
    expect(withHandoff.handoffs).toHaveLength(1);
    expect(legacy.handoffs).toEqual([]);
  });

  it('keeps old groups as they are', async () => {
    const { groupChatItems } = await load();
    const list = [{ id: 1, sender: null, text: 'Hallo' }, bubble(2, 'ava'), bubble(3, 'bea')];
    expect(groupChatItems(list).map(item => item.kind)).toEqual(['message', 'message', 'message']);
    expect(groupChatItems(null)).toEqual([]);
  });
});

describe('routeLineHtml', () => {
  const item = (members, text) => ({ kind: 'route', key: 'route-5', message: route(5, 1, text), members });

  it('is closed by default and lists every member text as a row inside the panel', async () => {
    const { routeLineHtml } = await load();
    const box = html(routeLineHtml(item([member(3, 'bea', 1, { text: 'Ich habe **geprüft**.' }), member(4, 'cy', 1)]), ctx));
    const button = box.querySelector('.hl-button');
    expect(button.getAttribute('aria-expanded')).toBe('false');
    expect(button.getAttribute('aria-controls')).toBe(box.querySelector('.hl-panel').id);
    expect(button.dataset.handoffToggle).toBe('route-5');
    expect(box.querySelector('.hl-main').textContent).toBe('Ava übernimmt, Bea und Cy haben mitgedacht');
    const rows = [...box.querySelectorAll('.hl-row')];
    expect(rows.map(row => row.querySelector('.hl-name').textContent)).toEqual(['Bea', 'Cy']);
    expect(rows[0].querySelector('strong, b:not(.hl-name)').textContent).toBe('geprüft');
    expect(rows[0].querySelector('[data-orb="bea"]')).not.toBeNull();
  });

  it('shows the files of a member text as cards', async () => {
    const { routeLineHtml } = await load();
    const box = html(routeLineHtml(item([member(3, 'bea', 1, { text: '', attachments: [{ id: 'f1', name: 'diff.patch' }] })]), ctx));
    expect(box.querySelector('.hl-files .file').textContent).toBe('diff.patch');
  });

  it('escapes the server text and has nothing to open without members', async () => {
    const { routeLineHtml } = await load();
    const box = html(routeLineHtml(item([], '<b>Ava</b> übernimmt'), ctx));
    expect(box.querySelector('.hl-button')).toBeNull();
    expect(box.textContent).toContain('<b>Ava</b> übernimmt');
    expect(box.querySelector('b')).toBeNull();
  });
});

describe('the handoff line in a group', () => {
  it('names the asker, the own chat does not', async () => {
    const { handoffLineHtml } = await load();
    const group = { role: 'sent', key: '1', messages: [handoffRow(1, handoff(7))], handoffs: [handoff(7)] };
    const own = html(handoffLineHtml(group, { ...ctx, group: false })).querySelector('.hl-text').textContent;
    const shown = html(handoffLineHtml(group, ctx)).querySelector('.hl-text').textContent;
    expect(own).toBe('Nachricht gesendet Bea');
    expect(shown).toBe('Ava Nachricht gesendet Bea');
  });
});
