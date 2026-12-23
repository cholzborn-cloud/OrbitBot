import { expect, test } from '@playwright/test';

// A pause or a usage limit holds work that would run later (Bot `waiting`): the main button stops it, although nothing works.

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  if (!bots.length) await request.post('/api/bots', { data: { name: 'Orbi' } });
});

test('held work turns the send button into the stop button, without a live line', async ({ page }) => {
  await page.route(url => url.pathname === '/api/state', async route => {
    const answer = await route.fetch();
    const state = await answer.json();
    state.bots = state.bots.map(bot => ({ ...bot, working: false, waiting: true }));
    await route.fulfill({ response: answer, json: state });
  });
  await page.route(url => url.pathname === '/api/events', route => route.abort());
  let stopped = 0;
  await page.route(url => /^\/api\/bots\/[^/]+\/stop$/.test(url.pathname), route => { stopped += 1; return route.fulfill({ json: { ok: true, stopped: false, droppedQueued: 1 } }); });
  await page.goto('/');
  const send = page.locator('#chatSend');
  await expect(send).toHaveAttribute('data-mode', 'stop');
  await expect(page.locator('.chat-live')).toHaveCount(0);
  await send.click();
  await expect.poll(() => stopped).toBe(1);
});
