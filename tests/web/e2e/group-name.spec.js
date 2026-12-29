import { expect, test } from '@playwright/test';
import { CARDS } from './helpers/cards.js';

// In a group the Orbi's name stands once above an answer, however many messages it has; it comes back when someone else
// wrote in between or a new request starts. The messages are written here; only the drawing is under test.

test('the name of an Orbi stands once per answer', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const [bot] = await (await request.get('/api/bots')).json();
  const other = await (await request.post('/api/bots', { data: { name: 'Zweitorbi' } })).json();
  const group = await (await request.post('/api/groups', { data: { name: 'Namen', members: [bot.id, other.id] } })).json();
  const at = Date.now() - 60000;
  const card = { kind: 'block', v: 1, rev: 1, ...CARDS.weather };
  const messages = [
    [null, 'Los', null],
    [bot.id, 'Eins', 1],
    [bot.id, 'Zwei', 1],
    [bot.id, '', 1, card],
    [bot.id, 'Drei', 1],
    [other.id, 'Dazwischen', 1],
    [bot.id, 'Vier', 1],
    [null, 'Noch was', null],
    [bot.id, 'Fünf', 8],
    [bot.id, 'Sechs', 11],
    [other.id, 'Alt eins', null],
    [other.id, 'Alt zwei', null],
    [bot.id, 'Sieben', 14],
    [bot.id, '', 14, null, 'Ich frage kurz nach.'],
    [bot.id, '', 15, null, 'Noch eine Frage.'],
  ].map(([sender, text, requestId, content, say], i) => ({ ...(say ? { kind: 'handoff', handoff: { id: `h${i}`, fromBot: sender, toBot: other.id, state: 'replied', say } } : {}), id: i + 1, groupId: group.id, sender, text, requestId, card: content || null, error: false, replyTo: null, reactions: [], attachments: [], cardAnswer: false, at: at + i * 1000 }));
  await page.route(`**/api/groups/${group.id}/messages*`, async route => {
    const real = await (await route.fetch()).json();
    await route.fulfill({ json: Array.isArray(real) ? messages : { ...real, messages, hasMore: false } });
  });
  try {
    await page.goto(`/#group=${group.id}`);
    await expect(page.locator('#chatColumn')).toContainText('Alt zwei');
    await expect(page.locator('#chatColumn .blk-card')).toHaveCount(1);
    // The chat from the top: every name, bubble and card as it stands there.
    const read = () => page.locator('#chatColumn').evaluate(column => [...column.querySelectorAll('.chat-sender, .chat-bubble, .blk-card')]
      .filter(el => !el.parentElement.closest('.blk-card'))
      .map(el => (el.matches('.chat-sender') ? `[${el.textContent.trim()}]` : el.matches('.blk-card') ? 'Karte' : el.textContent.trim())));
    expect(await read()).toEqual([
      'Los', `[${bot.name}]`, 'Eins', 'Zwei', 'Karte', 'Drei', '[Zweitorbi]', 'Dazwischen', `[${bot.name}]`, 'Vier',
      'Noch was', `[${bot.name}]`, 'Fünf', `[${bot.name}]`, 'Sechs', '[Zweitorbi]', 'Alt eins', 'Alt zwei',
      // The sentence before a handoff line is part of the answer; a new request names the Orbi again.
      `[${bot.name}]`, 'Sieben', 'Ich frage kurz nach.', `[${bot.name}]`, 'Noch eine Frage.',
    ]);
    // A message that is only a card leaves no empty gap: the card keeps the distance of a card, no more.
    const gap = await page.locator('#chatColumn').evaluate(column => {
      const card = column.querySelector('.blk-card'), bubbles = [...column.querySelectorAll('.chat-bubble')];
      const above = bubbles.find(el => el.textContent.trim() === 'Zwei');
      return Math.round(card.getBoundingClientRect().top - above.getBoundingClientRect().bottom);
    });
    expect(gap).toBe(8); // a card stands on its own (--karten-abstand)
  } finally {
    await request.delete(`/api/groups/${group.id}`);
    await request.delete(`/api/bots/${other.id}`);
  }
});

test('a message that is only a card takes no room of its own', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const [bot] = await (await request.get('/api/bots')).json();
  const at = Date.now() - 60000;
  const card = { kind: 'block', v: 1, rev: 1, ...CARDS.weather };
  const messages = [['user', 'Wetter?', 1], ['bot', '', 2, card], ['bot', 'Warm.', 2], ['bot', '', 2, card]]
    .map(([role, text, requestId, content], i) => ({ id: i + 1, botId: bot.id, role, text, requestId, card: content || null, error: false, fromBot: null, replyTo: null, reactions: [], attachments: [], cardAnswer: false, at: at + i * 1000 }));
  await page.route(`**/api/bots/${bot.id}/messages*`, async route => {
    const real = await (await route.fetch()).json();
    await route.fulfill({ json: Array.isArray(real) ? messages : { ...real, messages, hasMore: false } });
  });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#chatColumn .blk-card')).toHaveCount(2);
  const gaps = () => page.locator('#chatColumn').evaluate(column => {
    const boxes = [...column.querySelectorAll('.chat-bubble, .blk-card')].filter(el => !el.parentElement.closest('.blk-card'));
    return boxes.slice(1).map((el, i) => Math.round(el.getBoundingClientRect().top - boxes[i].getBoundingClientRect().bottom));
  });
  await expect.poll(gaps).toEqual([16, 8, 8]); // a new answer keeps its distance, its cards stand closer
});
