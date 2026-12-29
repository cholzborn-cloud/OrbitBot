import { afterEach, describe, expect, it } from 'vitest';

const NAMES = { ava: 'Ava', bea: 'Bea', cy: 'Cy', dan: 'Dan' };
const ctx = { nameOf: id => NAMES[id], botOf: id => (NAMES[id] ? { id, name: NAMES[id] } : null), orb: bot => `<i class="orb" data-orb="${bot.id}"></i>` };
const at = (h, m) => new Date(2026, 11, 7, h, m).getTime();

const hand = (id, extra = {}) => ({ id, rootId: 1, fromBot: 'ava', toBot: 'bea', say: 'Schau dir den Bericht an', brief: 'Bitte prüfe den Bericht.', reply: '', state: 'asked', reason: '', createdAt: at(14, 59), finishedAt: null, ...extra });
const sent = (id, handoff, extra = {}) => ({ id, role: 'sent', fromBot: handoff?.toBot, delegationId: handoff?.id, handoff, ...extra });
const html = markup => { const box = document.createElement('div'); box.innerHTML = markup; return box; };

const load = () => import('../../../crates/server/assets/handoff-line.js');
const line = (mod, group, extra = {}) => html(mod.handoffLineHtml(group, { ...ctx, ...extra })).firstElementChild;

describe('groupHandoffs', () => {
  it('merges consecutive sent rows with the same rootId into one line', async () => {
    const mod = await load();
    const items = mod.groupHandoffs([
      sent(1, hand(11, { toBot: 'bea' })), sent(2, hand(12, { toBot: 'cy' })), sent(3, hand(13, { toBot: 'dan' })),
    ]);
    expect(items).toHaveLength(1);
    expect(items[0].kind).toBe('line');
    expect(items[0].handoffs.map(h => h.id)).toEqual([11, 12, 13]);
    expect(items[0].messages.map(m => m.id)).toEqual([1, 2, 3]);
    expect(items[0].key).toBe('1');
  });

  it('keeps different roots and interrupting messages apart, and two lines from one sender become one', async () => {
    const mod = await load();
    const items = mod.groupHandoffs([
      sent(1, hand(11)), sent(2, hand(12, { rootId: 2 })), { id: 3, role: 'user', text: 'hi' }, sent(4, hand(13, { rootId: 2 })),
      { id: 5, role: 'peer', handoff: hand(14) }, { id: 6, role: 'peer', handoff: hand(15) },
    ]);
    expect(items.map(item => item.kind === 'line' ? `${item.role}:${item.handoffs.length}` : item.message.role)).toEqual(['sent:1', 'sent:1', 'user', 'sent:1', 'peer:2']);
  });

  it('does not merge the same handoff twice and ignores a missing rootId', async () => {
    const mod = await load();
    expect(mod.groupHandoffs([sent(1, hand(11)), sent(2, hand(11))])[0].handoffs).toHaveLength(1);
    expect(mod.groupHandoffs([sent(1, hand(11, { rootId: null })), sent(2, hand(12, { rootId: null }))])).toHaveLength(2);
  });

  it('keeps a reply row as its own line and it breaks a merge of sent rows', async () => {
    const mod = await load();
    const h = hand(11, { state: 'replied', reply: 'Fertig.' });
    const items = mod.groupHandoffs([sent(1, h), { id: 2, role: 'reply', handoff: h }, sent(3, hand(12))]);
    expect(items.map(item => `${item.role}:${item.handoffs.length}`)).toEqual(['sent:1', 'reply:1', 'sent:1']);
  });

  it('folds answers that arrive right after each other into one line, in any order', async () => {
    const mod = await load();
    const b = hand(12, { toBot: 'cy', rootId: 2, state: 'replied', reply: 'Cy fertig.' }), a = hand(11, { state: 'replied', reply: 'Bea fertig.' });
    const items = mod.groupHandoffs([sent(1, a), sent(2, b), { id: 3, role: 'bot', text: 'Ich frag beide.' }, { id: 4, role: 'reply', handoff: b }, { id: 5, role: 'reply', handoff: a }]);
    expect(items.map(item => `${item.kind}:${item.role || ''}:${item.handoffs?.length ?? ''}`)).toEqual(['line:sent:1', 'line:sent:1', 'message::', 'line:reply:2']);
    expect(mod.lineText(items[3], ctx).main).toBe('Nachricht von Cy und Bea');
    const failed = hand(13, { toBot: 'dan', state: 'failed' });
    const apart = mod.groupHandoffs([{ id: 6, role: 'reply', handoff: b }, { id: 7, role: 'reply', handoff: failed }]);
    expect(apart.map(item => mod.lineText(item, ctx).main)).toEqual(['Nachricht von Cy', 'Keine Antwort von Dan']);
  });

  it('shows one answer line per handoff: the later task-done row of the same handoff adds none', async () => {
    const mod = await load();
    const h = hand(11, { state: 'replied', reply: 'Adler.' });
    const items = mod.groupHandoffs([sent(1, h), { id: 2, role: 'reply', handoff: h }, { id: 3, role: 'bot', text: 'Bea sagt Adler.' }, { id: 4, role: 'reply', handoff: h }]);
    expect(items.map(item => item.kind === 'line' ? item.role : 'message')).toEqual(['sent', 'reply', 'message']);
  });

  it('shows a chained handoff only at the person\'s level: A\'s chat has its own line, B\'s ask to C stays in B\'s chat', async () => {
    const mod = await load();
    const ab = hand(11, { state: 'replied', reply: 'Erledigt.' }), bc = hand(12, { fromBot: 'bea', toBot: 'cy', rootId: 1 });
    const inA = mod.groupHandoffs([sent(1, ab), { id: 2, role: 'reply', handoff: ab }]);
    expect(inA.map(item => mod.lineText(item, ctx).main)).toEqual(['Nachricht gesendet Bea', 'Nachricht von Bea']);
    expect(html(inA.map(item => mod.handoffLineHtml(item, ctx)).join('')).textContent).not.toContain('Cy');
    const inB = mod.groupHandoffs([{ id: 3, role: 'peer', handoff: ab }, sent(4, bc)]);
    expect(inB.map(item => mod.lineText(item, ctx).main)).toEqual(['Nachricht von Ava', 'Nachricht gesendet Cy']);
  });

  it('turns an old row without handoff into an empty line and passes other messages through', async () => {
    const mod = await load();
    const items = mod.groupHandoffs([{ id: 1, role: 'sent', fromBot: 'bea' }, { id: 2, role: 'bot', text: 'x' }, null].filter(Boolean));
    expect(items[0]).toMatchObject({ kind: 'line', handoffs: [] });
    expect(items[1]).toEqual({ kind: 'message', message: { id: 2, role: 'bot', text: 'x' } });
    expect(mod.groupHandoffs(undefined)).toEqual([]);
  });
});

describe('labels', () => {
  const text = async (rows, extra = {}) => {
    const mod = await load();
    return mod.lineText(mod.groupHandoffs(rows)[0], { ...ctx, ...extra }).main;
  };

  it('writes one quiet sentence without state words, unless it was stopped', async () => {
    for (const state of ['asked', 'working', 'replied', 'quiet', 'failed', 'expired']) expect(await text([sent(1, hand(11, { state }))])).toBe('Nachricht gesendet Bea');
  });

  it('names two Orbis and counts more', async () => {
    expect(await text([sent(1, hand(11)), sent(2, hand(12, { toBot: 'cy' }))])).toBe('Nachricht gesendet Bea und Cy');
    expect(await text([sent(1, hand(11)), sent(2, hand(12, { toBot: 'cy' })), sent(3, hand(13, { toBot: 'dan' }))])).toBe('Nachricht gesendet 3 Orbis');
  });

  it('labels the worker side and the answer', async () => {
    expect(await text([{ id: 5, role: 'peer', handoff: hand(14) }])).toBe('Nachricht von Ava');
    expect(await text([{ id: 5, role: 'reply', handoff: hand(14, { state: 'replied', reply: 'ok' }) }])).toBe('Nachricht von Bea');
  });

  it('says kindly when an answer did not come, without state colours', async () => {
    for (const state of ['failed', 'expired']) expect(await text([{ id: 5, role: 'reply', handoff: hand(14, { state, reason: 'Zeitlimit.' }) }])).toBe('Keine Antwort von Bea');
    expect(await text([{ id: 5, role: 'reply', handoff: hand(14, { state: 'stopped' }) }])).toBe('Angehalten: Bea');
    expect(await text([{ id: 5, role: 'reply', handoff: hand(14, { state: 'quiet' }) }])).toBe('Keine Antwort von Bea');
    const mod = await load();
    const failed = line(mod, mod.groupHandoffs([{ id: 5, role: 'reply', handoff: hand(14, { state: 'failed', reason: 'Bea war zu lange dran.' }) }])[0]);
    expect(failed.querySelector('.hl-button').textContent).toBe('Keine Antwort von Bea');
    expect(failed.textContent).not.toContain('zu lange dran'); // the reason is on the pair page, not on the quiet line
  });

  it('says in both chats that a handoff was stopped', async () => {
    const stopped = hand(11, { state: 'stopped' });
    expect(await text([sent(1, stopped)])).toBe('Nachricht gesendet Bea · angehalten');
    expect(await text([{ id: 5, role: 'peer', handoff: stopped }])).toBe('Nachricht von Ava · angehalten');
    expect(await text([sent(1, stopped), sent(2, hand(12, { toBot: 'cy' }))])).toBe('Nachricht gesendet Bea und Cy · 1 von 2 angehalten');
  });

  it('says a stop once: in the answer line, else on the sent line, and the row of the stop only without them', async () => {
    const mod = await load(), stopped = (id, extra) => hand(id, { state: 'stopped', finishedAt: at(15, 1), ...extra });
    const texts = rows => mod.groupHandoffs(rows).map(group => mod.lineText(group, ctx).main);
    const reply = { id: 5, role: 'reply', handoff: stopped(11) };
    expect(texts([sent(1, stopped(11)), reply])).toEqual(['Nachricht gesendet Bea', 'Angehalten: Bea']);
    expect(texts([sent(1, stopped(11)), sent(2, stopped(12, { toBot: 'cy' })), reply])).toEqual(['Nachricht gesendet Bea und Cy · 1 von 2 angehalten', 'Angehalten: Bea']);
    const row = (id, time) => ({ id, role: 'status', msgKind: 'stopped', text: 'Angehalten', at: time });
    expect([...mod.toldStops([sent(1, stopped(11)), row(8, at(15, 1) + 40), row(9, at(15, 2))])]).toEqual(['8']);
    expect([...mod.toldStops([sent(1, hand(11)), row(8, at(15, 1))])]).toEqual([]);
    expect([...mod.toldStops([{ id: 1, role: 'peer', handoff: stopped(11) }, row(8, at(15, 1))])]).toEqual([]); // the Orbi's own stopped work beside a job of another
  });

  it('shows stopped work as one quiet line, no bubble', async () => {
    const mod = await load(), box = document.createElement('div');
    box.innerHTML = mod.stopLineHtml({ id: 9, role: 'status', msgKind: 'stopped', text: 'Angehalten' });
    expect(box.textContent).toBe('Angehalten');
    expect(box.querySelector('.chat-system[data-message-id="9"]')).not.toBeNull();
    expect(box.querySelector('.chat-bubble')).toBeNull();
  });

  it('stops exactly the open handoffs of a line', async () => {
    const mod = await load(), asked = [], column = document.createElement('div');
    const rows = [sent(1, hand(11)), sent(2, hand(12, { toBot: 'cy', state: 'replied' }))];
    column.innerHTML = mod.handoffLineHtml(mod.groupHandoffs(rows)[0], ctx);
    mod.bindHandoffLines(column, { stop: id => { asked.push(id); } });
    column.querySelector('.hl-stop').click();
    expect(asked).toEqual(['11']);
    const over = line(mod, mod.groupHandoffs([sent(1, hand(11, { state: 'stopped' }))])[0]);
    expect(over.querySelector('.hl-stop')).toBeNull();
  });

  it('says in the chat the person asked in that the other Orbi waits for an approval, also after its answer', async () => {
    const mod = await load();
    for (const state of ['working', 'replied']) {
      const link = line(mod, mod.groupHandoffs([sent(1, hand(11, { state, approval: 4 }))])[0]).querySelector('.hl-approval');
      expect(link.textContent).toBe('Bea wartet auf deine Freigabe');
      expect(link.getAttribute('href')).toBe('#bot=bea');
    }
    expect(line(mod, mod.groupHandoffs([sent(1, hand(11, { state: 'replied', approval: null }))])[0]).querySelector('.hl-approval')).toBeNull();
    expect(line(mod, mod.groupHandoffs([{ id: 1, role: 'peer', handoff: hand(11, { approval: 4 }) }])[0]).querySelector('.hl-approval')).toBeNull();
  });

  it('names the asker in a group', async () => {
    expect(await text([sent(1, hand(11))], { group: true })).toBe('Ava Nachricht gesendet Bea');
  });
});

describe('handoffLineHtml', () => {
  it('escapes say, brief, reply, reason and names', async () => {
    const mod = await load();
    const evil = '<img src=x onerror=alert(1)>';
    const group = mod.groupHandoffs([sent(1, hand(11, { say: evil, brief: `${evil} <script>bad()</script>`, reply: evil, state: 'replied' }))])[0];
    const box = html(mod.handoffLineHtml(group, { ...ctx, nameOf: () => evil }));
    expect(box.querySelector('img')).toBeNull();
    expect(box.querySelector('script')).toBeNull();
    expect(box.querySelector('.hl-text').textContent).toContain(evil);
    expect(box.querySelector('.hl-button').title).not.toContain('<');
  });

  it('renders a fan-out as one line with the avatar stack, never with the brief or the answer', async () => {
    const mod = await load();
    const group = mod.groupHandoffs([
      sent(1, hand(11, { toBot: 'bea', brief: 'Das ist **wichtig**', reply: '- eins\n- zwei', state: 'replied' })),
      sent(2, hand(12, { toBot: 'cy', state: 'working' })), sent(3, hand(13, { toBot: 'dan' })),
    ])[0];
    const root = line(mod, group);
    expect([...root.querySelectorAll('.hl-stack .orb')].map(el => el.dataset.orb)).toEqual(['bea', 'cy', 'dan']);
    expect(root.querySelector('.hl-text').textContent).toBe('Nachricht gesendet 3 Orbis');
    expect(root.querySelector('.hl-wait, .hl-chev, .hl-panel, [aria-expanded]')).toBeNull();
    expect(root.textContent).not.toContain('wichtig');
    expect(root.getAttribute('aria-busy')).toBe('true');
  });

  it('renders a single line without a stack, with the entry animation only while young', async () => {
    const mod = await load();
    const group = mod.groupHandoffs([sent(7, hand(11))])[0];
    expect(line(mod, group).querySelector('.hl-stack')).toBeNull();
    expect(line(mod, group).classList.contains('chat-entry-in')).toBe(false);
    const young = line(mod, group, { age: 80 });
    expect(young.classList.contains('chat-entry-in')).toBe(true);
    expect(young.dataset.entryAge).toBe('80');
    expect(line(mod, group, { age: 900 }).classList.contains('chat-entry-in')).toBe(false);
  });

  it('shows an old row closed, without a button and without text of the message', async () => {
    const mod = await load();
    const [group] = mod.groupHandoffs([{ id: 9, role: 'sent', fromBot: 'bea', text: 'geheimer Brief' }]);
    const root = line(mod, group);
    expect(root.querySelector('button')).toBeNull();
    expect(root.querySelector('[aria-expanded]')).toBeNull();
    expect(root.textContent).toBe('Nachricht gesendet an Bea');
    expect(root.textContent).not.toContain('geheimer');
    const [peer] = mod.groupHandoffs([{ id: 10, role: 'peer', fromBot: 'ava' }]);
    expect(line(mod, peer).textContent).toBe('Nachricht von Ava');
  });

  it('falls back to an initial when no orb function is given', async () => {
    const mod = await load();
    const group = mod.groupHandoffs([sent(1, hand(11)), sent(2, hand(12, { toBot: 'cy' }))])[0];
    const root = html(mod.handoffLineHtml(group, { nameOf: ctx.nameOf })).firstElementChild;
    expect([...root.querySelectorAll('.hl-who .hl-dot')].map(el => el.textContent)).toEqual(['B', 'C']);
  });
});

describe('the pair page link', () => {
  const mount = async (rows, extra = {}) => {
    const mod = await load();
    const [group] = mod.groupHandoffs(rows);
    const root = document.createElement('div');
    root.innerHTML = mod.handoffLineHtml(group, { ...ctx, ...extra });
    document.body.append(root);
    mod.bindHandoffLines(root);
    return { mod, root, group };
  };
  afterEach(() => { document.body.innerHTML = ''; location.hash = ''; });

  it('names the pair with the Orbi of the chat first: the asker in the asking chat, the asked Orbi in its own', async () => {
    const mod = await load();
    const h = hand(11);
    expect(mod.pairOf(mod.groupHandoffs([sent(1, h)])[0])).toEqual(['ava', 'bea']);
    expect(mod.pairOf(mod.groupHandoffs([{ id: 2, role: 'reply', handoff: h }])[0])).toEqual(['ava', 'bea']);
    expect(mod.pairOf(mod.groupHandoffs([{ id: 3, role: 'peer', handoff: h }])[0])).toEqual(['bea', 'ava']);
    expect(mod.parsePairHash(mod.pairHash('ava', 'bea')).b).toBe('bea');
    expect(mod.parsePairHash('#bot=ava')).toBeNull();
  });

  it('a fan-out line knows one pair per asked Orbi and opens a menu with one conversation each', async () => {
    const { root, mod, group } = await mount([sent(41, hand(11, { toBot: 'bea' })), sent(42, hand(12, { toBot: 'cy' })), sent(43, hand(13, { toBot: 'zed' }))]);
    expect(mod.pairsOf(group)).toEqual([['ava', 'bea'], ['ava', 'cy'], ['ava', 'zed']]);
    const button = root.querySelector('button');
    expect(button.dataset.handoffPair).toBe('#pair=ava,bea #pair=ava,cy #pair=ava,zed');
    expect(button.getAttribute('aria-haspopup')).toBe('menu');
    button.click();
    const items = [...document.querySelectorAll('[role="menuitem"]')];
    expect(items.map(item => item.textContent.trim())).toEqual(['Mit Bea', 'Mit Cy', 'Mit einem Orbi']); // an unknown Orbi is named kindly
    items[1].click();
    expect(location.hash).toBe('#pair=ava,cy');
  });

  it('a second press on a fan-out line closes its menu instead of opening it again', async () => {
    const { root } = await mount([sent(44, hand(11, { toBot: 'bea' })), sent(45, hand(12, { toBot: 'cy' }))]);
    const button = root.querySelector('button');
    const menus = () => [...document.querySelectorAll('.context-menu__popover')].filter(p => !p.dataset.exiting);
    button.click();
    expect(menus()).toHaveLength(1);
    expect(button.getAttribute('aria-expanded')).toBe('true');
    button.click();
    expect(menus()).toHaveLength(0);
    expect(button.getAttribute('aria-expanded')).toBe('false');
    expect(location.hash).toBe('');
  });

  it('is a plain button that goes to the page on click, once, and has no panel', async () => {
    const { root } = await mount([sent(31, hand(11, { reply: 'Antwort **da**', state: 'replied' }))]);
    const button = root.querySelector('button');
    expect(button.type).toBe('button');
    expect(button.dataset.handoffPair).toBe('#pair=ava,bea');
    expect(button.title).toBe('Unterhaltung öffnen');
    expect(root.querySelector('[aria-expanded], .hl-panel')).toBeNull();
    button.click();
    expect(location.hash).toBe('#pair=ava,bea');
  });

  it('opens from an old row too, when both Orbis are known', async () => {
    const { root } = await mount([{ id: 9, role: 'sent', botId: 'ava', fromBot: 'bea', text: 'geheimer Brief' }]);
    const button = root.querySelector('.hl-legacy button');
    expect(button.dataset.handoffPair).toBe('#pair=ava,bea');
    expect(root.textContent).toBe('Nachricht gesendet an Bea');
    button.click();
    expect(location.hash).toBe('#pair=ava,bea');
  });

  it('keeps the routing line of a group a disclosure', async () => {
    const mod = await load();
    const item = { kind: 'route', key: 'route-5', message: { id: 5, text: 'Bea übernimmt', requestId: 3 }, members: [{ id: 6, sender: 'cy', text: 'Ich denke mit.' }] };
    const root = document.createElement('div');
    root.innerHTML = mod.routeLineHtml(item, ctx);
    document.body.append(root);
    mod.bindHandoffLines(root);
    const button = root.querySelector('button');
    expect(button.getAttribute('aria-expanded')).toBe('false');
    button.click();
    expect(button.getAttribute('aria-expanded')).toBe('true');
    expect(location.hash).toBe('');
  });
});

describe('the asker\'s sentence', () => {
  it('is a bubble above a sent line, once for a fan-out, never for the brief, answer or worker line', async () => {
    const mod = await load();
    const sayBubble = (text, id) => `<p class="say" data-from="${id}">${text}</p>`;
    const one = html(mod.handoffLineHtml(mod.groupHandoffs([sent(1, hand(11, { say: 'Das geb ich an Bea weiter.' })), sent(2, hand(12, { toBot: 'cy', say: 'zweite' }))])[0], { ...ctx, sayBubble }));
    expect(one.querySelectorAll('.say')).toHaveLength(1);
    expect(one.querySelector('.say').textContent).toBe('Das geb ich an Bea weiter.');
    expect(one.querySelector('.say').nextElementSibling.classList.contains('hl-line')).toBe(true);
    const none = html(mod.handoffLineHtml(mod.groupHandoffs([sent(1, hand(11, { say: '' }))])[0], { ...ctx, sayBubble }));
    expect(none.querySelector('.say')).toBeNull();
    for (const role of ['peer', 'reply']) expect(html(mod.handoffLineHtml(mod.groupHandoffs([{ id: 3, role, handoff: hand(14) }])[0], { ...ctx, sayBubble })).querySelector('.say')).toBeNull();
  });

  it('hands the asked Orbis to the bubble so their names become the inline mention', async () => {
    const mod = await load(), seen = [];
    mod.handoffLineHtml(mod.groupHandoffs([sent(1, hand(11)), sent(2, hand(12, { toBot: 'cy' }))])[0], { ...ctx, sayBubble: (_text, from, to) => { seen.push([from, to]); return ''; } });
    expect(seen).toEqual([['ava', ['bea', 'cy']]]);
  });
});

describe('saidBefore', () => {
  const bubble = extra => ({ id: 5, role: 'bot', text: 'Ich hol dir von beiden einen Tipp.', msgKind: 'interim', requestId: 4, ...extra });
  it('an interim right before the line is its announcement', async () => {
    const mod = await load();
    expect(mod.saidBefore(bubble(), sent(6, hand(11)))).toBe(true);
  });
  it('stays the announcement after the final took its place', async () => {
    const mod = await load();
    expect(mod.saidBefore(bubble({ msgKind: 'final', createdAt: 1000 }), sent(6, hand(11), { createdAt: 4000 }))).toBe(true);
    // An earlier turn's answer minutes before is not the announcement.
    expect(mod.saidBefore(bubble({ msgKind: 'final', createdAt: 1000 }), sent(6, hand(11), { createdAt: 241000 }))).toBe(false);
  });
  it('a bubble of another request, an error, a card or an empty text is none', async () => {
    const mod = await load();
    expect(mod.saidBefore(bubble({ msgKind: 'final', requestId: 2 }), sent(6, hand(11), { requestId: 4 }))).toBe(false);
    expect(mod.saidBefore(bubble({ error: true }), sent(6, hand(11)))).toBe(false);
    expect(mod.saidBefore(bubble({ card: { kind: 'question' } }), sent(6, hand(11)))).toBe(false);
    expect(mod.saidBefore(bubble({ text: '  ' }), sent(6, hand(11)))).toBe(false);
    expect(mod.saidBefore({ id: 5, role: 'user', text: 'Hallo' }, sent(6, hand(11)))).toBe(false);
  });
});

describe('fromOrbi', () => {
  it('counts direct Orbi bubbles and group member lines, not user, status, member or handoff rows', async () => {
    const mod = await load();
    expect(mod.fromOrbi({ role: 'bot', text: 'Hi' })).toBe(true);
    expect(mod.fromOrbi({ role: 'user', text: 'Hi' })).toBe(false);
    expect(mod.fromOrbi({ sender: 'ava', text: 'Hi', msgKind: 'final' })).toBe(true);
    expect(mod.fromOrbi({ sender: null, text: 'Hi' })).toBe(false);
    expect(mod.fromOrbi({ sender: null, text: 'Stand', kind: 'status_answer' })).toBe(false);
    expect(mod.fromOrbi({ sender: 'ava', text: 'Hi', msgKind: 'member' })).toBe(false);
    expect(mod.fromOrbi({ sender: 'ava', text: '', msgKind: 'handoff' })).toBe(false);
  });
});

// First live user test: the asked Orbi's chat stacked "Nachricht von Orbi" line under line.
describe('lines that would read the same', () => {
  const peer = (id, fromBot, extra = {}) => ({ id, role: 'peer', fromBot, handoff: { id: `d${id}`, rootId: id, fromBot, toBot: 'me', state: 'replied' }, ...extra });

  it('become one when they follow each other', async () => {
    const { groupHandoffs } = await load();
    const items = groupHandoffs([peer(1, 'orbi'), peer(2, 'orbi'), peer(3, 'orbi')]);
    expect(items).toHaveLength(1);
    expect(items[0].messages.map(m => m.id)).toEqual([1, 2, 3]);
  });

  it('stay apart for another sender, after a message, and for old rows of another sender', async () => {
    const { groupHandoffs } = await load();
    expect(groupHandoffs([peer(1, 'orbi'), peer(2, 'mia')])).toHaveLength(2);
    expect(groupHandoffs([peer(1, 'orbi'), { id: 9, role: 'bot', text: 'Fertig.' }, peer(2, 'orbi')])).toHaveLength(3);
    const old = (id, fromBot) => ({ id, role: 'peer', fromBot });
    expect(groupHandoffs([old(1, 'orbi'), old(2, 'orbi')])).toHaveLength(1);
    expect(groupHandoffs([old(1, 'orbi'), old(2, 'mia')])).toHaveLength(2);
  });

  it('merges sent rows to the same Orbi unless the later one has its own sentence', async () => {
    const { groupHandoffs } = await load();
    const sent = (id, say) => ({ id, role: 'sent', handoff: { id: `d${id}`, rootId: id, fromBot: 'me', toBot: 'bea', state: 'asked', say } });
    expect(groupHandoffs([sent(1), sent(2)])).toHaveLength(1);
    expect(groupHandoffs([sent(1), sent(2, 'Und noch eins.')])).toHaveLength(2);
  });
});
