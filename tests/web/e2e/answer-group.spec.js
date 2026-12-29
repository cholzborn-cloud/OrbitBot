import { expect, test } from '@playwright/test';

// An answer with several cards looks like one result: one width, a small distance inside the answer. Only messages
// join with tight corners, every card stands on its own. The messages are written here; only the drawing is under test. A block of
// the same request as the one above carries `data-same-request`; the test sets it itself.

const card = (type, more) => ({ kind: 'block', v: 1, rev: 1, type, ...more });
const grid = card('grid', { columns: ['Shop', 'Preis'], rows: [['Otto', '109 €']] });
const table = card('table', { place: 'Sal Grosso', people: 2, when: 'Mi., 19:00' });

test('cards of one answer share the edges and stand on their own, another request keeps its distance', async ({ page, request }) => {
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
  // `marked` sets or takes off the mark and measures in one step, so a redraw cannot come in between.
  const measure = marked => page.evaluate(marked => {
    let bot = false;
    for (const block of document.querySelector('#chatColumn').children) {
      const mine = block.matches('.chat-run.from-bot');
      block.toggleAttribute('data-same-request', marked && mine && bot);
      bot = mine;
    }
    const boxes = [...document.querySelectorAll('#chatColumn :is(.chat-bubble.bot, .blk-card, .approval-card)')];
    return boxes.map((el, i) => {
      const r = el.getBoundingClientRect(), s = getComputedStyle(el);
      return { width: Math.round(r.width), left: Math.round(r.left), gap: i ? Math.round(r.top - boxes[i - 1].getBoundingClientRect().bottom) : 0, corners: [s.borderTopLeftRadius, s.borderTopRightRadius, s.borderBottomRightRadius, s.borderBottomLeftRadius] };
    });
  }, marked);
  // The chat may set the mark itself (a block of the same request): measure without it first.
  const before = await measure(false);
  expect(before[1].gap, 'without the mark the normal distance stays').toBe(16);
  const [say, first, again, other, approval, next] = await measure(true);
  expect([first, again, other, approval].map(box => box.width)).toEqual([560, 560, 560, 560]);
  expect(new Set([say, first, again, other, approval].map(box => box.left)).size).toBe(1);
  expect([first.gap, again.gap, other.gap, approval.gap]).toEqual([8, 8, 8, 8]);
  // Only messages join: every card, and the message above a card, keeps all four corners.
  for (const box of [say, first, again, other, approval]) expect(new Set(box.corners)).toEqual(new Set(say.corners.slice(0, 1)));
  expect(say.corners[0]).not.toBe('4px');
  expect(next.gap, 'another request').toBeGreaterThan(16);
});
