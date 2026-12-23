import { expect, test } from '@playwright/test';

// Two open windows show the same Orbi that has no model yet. Showing it must not write: both saving at once
// ended in a 409 and the hint "changed somewhere else", although nothing was touched.
const models = [{ id: 'gpt-5', label: 'GPT 5', efforts: ['low', 'medium', 'high'] }, { id: 'gpt-4', label: 'GPT 4', efforts: ['low', 'medium', 'high'] }];
const conflictText = 'Das wurde gerade woanders geändert';

test('two windows: showing writes nothing, a message saves the model, a real conflict keeps the hint', async ({ browser, request, baseURL }) => {
  await request.put('/api/settings', { data: { setupDone: true, language: 'de' } });
  const bot = await (await request.post('/api/bots', { data: { name: 'Zweifenster', harness: 'codex' } })).json();
  await request.post(`/api/bots/${bot.id}/stop`, { data: {} });
  await request.post(`/api/bots/${bot.id}/pause`, { data: { paused: true } });
  const read = async () => (await (await request.get('/api/bots')).json()).find(item => item.id === bot.id);
  const context = await browser.newContext({ baseURL, locale: 'de-DE' });
  const writes = [];
  context.on('request', sent => { if (sent.method() === 'PATCH') writes.push(sent.url()); });
  await context.route('**/api/harnesses/*/models*', route => route.fulfill({ json: { models: route.request().url().includes('/codex/') ? models : [] } }));
  try {
    const first = await context.newPage(), second = await context.newPage();
    for (const page of [first, second]) await page.goto(`/#bot=${bot.id}`);
    for (const page of [first, second]) await expect(page.locator('#chatModel')).toContainText('GPT 5');
    await first.waitForTimeout(1000);
    expect(writes).toEqual([]);
    for (const page of [first, second]) await expect(page.getByText(conflictText)).toHaveCount(0);

    await first.locator('#chatInput').fill('Hallo');
    await first.locator('#chatInput').press('Enter');
    await expect.poll(async () => (await read()).model).toBe('gpt-5');
    for (const page of [first, second]) await expect(page.getByText(conflictText)).toHaveCount(0);

    // A choice made by the user that meets a real conflict still says so.
    await second.route(`**/api/bots/${bot.id}`, route => route.request().method() === 'PATCH'
      ? route.fulfill({ status: 409, json: { code: 'stale_version', error: 'stale version' } }) : route.fallback());
    await second.locator('#chatModel').click();
    await second.locator('#chatModelMenu [data-fold]').first().click(); // the older model is folded away
    await second.locator('#chatModelMenu .model-selector__item', { hasText: 'GPT 4' }).click();
    await expect(second.getByText(conflictText)).toBeVisible();
  } finally {
    await context.close();
    await request.delete(`/api/bots/${bot.id}`);
  }
});
