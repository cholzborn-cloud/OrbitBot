import { expect, test } from '@playwright/test';

// An answer with several cards looks like one result: one width, the bubbles' distance inside the answer, tight corners
// between its boxes, cards of one kind joined. The messages are written here; only the drawing is under test. A block of
// the same request as the one above carries `data-same-request`; the test sets it on the bot's blocks itself.

const card = (type, more) => ({ kind: 'block', v: 1, rev: 1, type, ...more });
const grid = card('grid', { columns: ['Shop', 'Preis'], rows: [['Otto', '109 €']] });
const table = card('table', { place: 'Sal Grosso', people: 2, when: 'Mi., 19:00' });

test('cards of one answer share the edges and hold together, another request keeps its distance', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const [bot] = await (await request.get('/api/bots')).json();
  const at = Date.now() - 60000;
  const messages = [
    ['user', 'Alles'],
    ['bot', 'Hier.', { kind: 'stack', v: 1, rev: 1, cards: [grid, grid, table] }],
    ['bot', '', { kind: 'approval', approvalId: 1, status: 'pending', reason: 'nachricht', sentence: { de: 'Schickt eine Mail.', en: 'Sends a mail.' } }],
    ['user', 'Und noch was'],
    ['bot', 'Klar.'],
  ].map(([role, text, content], i) => ({ id: i + 1, botId: bot.id, role, text, card: content || null, error: false, fromBot: null, replyTo: null, reactions: [], attachments: [], cardAnswer: false, statusAsk: false, at: at + i * 1000 }));
  await page.route(`**/api/bots/${bot.id}/messages*`, async route => {
    const real = await (await route.fetch()).json();
    await route.fulfill({ json: Array.isArray(real) ? messages : { ...real, messages, hasMore: false } });
  });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#chatColumn .approval-card')).toHaveCount(1);
  const measure = (unmarked = false) => page.evaluate(unmarked => {
    if (unmarked) for (const block of document.querySelectorAll('#chatColumn > [data-same-request]')) block.removeAttribute('data-same-request');
    const boxes = [...document.querySelectorAll('#chatColumn :is(.chat-bubble.bot, .blk-card, .approval-card)')];
    return boxes.map((el, i) => {
      const r = el.getBoundingClientRect(), s = getComputedStyle(el);
      return { width: Math.round(r.width), left: Math.round(r.left), gap: i ? Math.round(r.top - boxes[i - 1].getBoundingClientRect().bottom) : 0, top: [s.borderTopLeftRadius, s.borderTopRightRadius] };
    });
  }, unmarked);
  // The chat may set the mark itself (a block of the same request): start from a chat without it.
  // Taken off and measured in one step, so a redraw cannot come in between.
  const before = await measure(true);
  expect(before[1].gap, 'without the mark the normal distance stays').toBe(16);
  await page.evaluate(() => {
    let bot = false;
    for (const block of document.querySelector('#chatColumn').children) {
      const mine = block.matches('.chat-run.from-bot');
      if (mine && bot) block.setAttribute('data-same-request', '');
      bot = mine;
    }
  });
  const [say, first, again, other, approval, next] = await measure();
  expect([first, again, other, approval].map(box => box.width)).toEqual([560, 560, 560, 560]);
  expect(new Set([say, first, again, other, approval].map(box => box.left)).size).toBe(1);
  expect([first.gap, again.gap, other.gap, approval.gap]).toEqual([4, 2, 4, 4]);
  expect(first.top[0]).toBe('4px');
  expect(again.top).toEqual(['4px', '4px']);
  expect(other.top[1]).not.toBe('4px');
  expect(next.gap, 'another request').toBeGreaterThan(16);
});
