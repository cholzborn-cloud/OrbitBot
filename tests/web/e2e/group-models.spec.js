import { expect, test } from '@playwright/test';

// A group has its own models (ADR 20): choosing one there never changes the Orbi's direct chat.
test('group: the model button works like in a direct chat and saves one model for the group only', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = [];
  for (const name of ['Grupa', 'Grupb']) bots.push(await (await request.post('/api/bots', { data: { name, harness: 'claude' } })).json());
  const group = await (await request.post('/api/groups', { data: { name: 'Modelltest', members: bots.map(bot => bot.id) } })).json();
  const models = [{ id: 'opus-5-5', label: 'Opus 5.5', efforts: ['low', 'medium', 'high'] }, { id: 'sonnet-5-5', label: 'Sonnet 5.5', efforts: ['low', 'medium', 'high'] }];
  await page.route('**/api/harnesses/*/models*', route => route.fulfill({ json: { models: route.request().url().includes('/claude/') ? models : [] } }));
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  try {
    await page.goto(`/#group=${group.id}`);
    await expect(page.locator('#chatName')).toHaveText('Modelltest');
    const button = page.locator('#chatModel');
    await expect(button).toBeVisible();
    await button.click();
    const picker = page.locator('#chatModelMenu');
    await expect(picker).toBeVisible();
    await picker.locator('.model-selector__item', { hasText: 'Sonnet 5.5' }).click();
    const read = async () => (await (await request.get('/api/groups')).json()).find(item => item.id === group.id);
    await expect.poll(async () => (await read()).model).toBe('sonnet-5-5');
    await expect(button).toContainText('Sonnet 5.5');
    for (const bot of await (await request.get('/api/bots')).json()) expect(bot.model).not.toBe('sonnet-5-5');
    await page.screenshot({ path: 'test-results/group-models.png' });
    expect(errors).toEqual([]);
  } finally {
    await request.delete(`/api/groups/${group.id}`);
    for (const bot of bots) await request.delete(`/api/bots/${bot.id}`);
  }
});
