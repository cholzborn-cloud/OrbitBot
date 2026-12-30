import { expect, test } from '@playwright/test';

// A draft card the server marked `replaced` is gone from the chat; only the new version shows (messages are mocked).
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  if (!bots.length) await request.post('/api/bots', { data: { name: 'Orbi' } });
});

test('a replaced draft is hidden and the new one stays sendable', async ({ page }) => {
  const [bot] = await (await page.request.get('/api/bots')).json();
  const now = Date.now();
  const card = (status, body) => ({ kind: 'draft', status, channel: 'email', recipients: ['anna@example.org'], subject: 'Hallo', body, options: ['Senden', 'Bearbeiten', 'Verwerfen'] });
  const messages = [
    { id: 1, botId: bot.id, role: 'user', text: 'Schreib Anna.', at: now - 120000, status: 'done' },
    { id: 2, botId: bot.id, role: 'bot', text: '', at: now - 60000, status: 'done', card: card('replaced', 'Alte Fassung') },
    { id: 3, botId: bot.id, role: 'bot', text: '', at: now - 30000, status: 'done', card: card('draft', 'Neue Fassung') },
  ];
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue());
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('.chat-card.draft')).toHaveCount(1);
  await expect(page.locator('.chat-card.draft [data-draft="send"]')).toHaveCount(1);
  await expect(page.locator('#chatColumn')).not.toContainText('Alte Fassung');
  if (process.env.SHOT) await page.locator('.chat-card.draft').screenshot({ path: process.env.SHOT });
});

// B021: the Orbi asked twice for the address of one purchase, and two equal forms stood in the chat.
test('a replaced address form is hidden and the new one stays to fill in', async ({ page }) => {
  const [bot] = await (await page.request.get('/api/bots')).json();
  const now = Date.now();
  const card = status => ({ kind: 'secureForm', status, secretKind: 'address', secretName: 'Lieferadresse', shop: 'Amazon', fields: ['name', 'street', 'zip', 'city'], ...(status === 'replaced' ? { replacedBy: 4 } : {}) });
  const messages = [
    { id: 1, botId: bot.id, role: 'user', text: 'Kauf das Ladegerät.', at: now - 120000, status: 'done' },
    { id: 2, botId: bot.id, role: 'bot', text: '', at: now - 90000, status: 'done', card: card('replaced') },
    { id: 3, botId: bot.id, role: 'user', text: 'Kaufen!', at: now - 60000, status: 'done' },
    { id: 4, botId: bot.id, role: 'bot', text: '', at: now - 30000, status: 'done', card: card('pending') },
  ];
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue());
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('.chat-secure')).toHaveCount(1);
  await expect(page.locator('.chat-secure[data-message-id="4"] [data-secure-open]')).toBeVisible();
});

// B035: the corrected sentence of a pupil, bold inside italics, stood in the chat with raw stars.
test('bold inside italics shows in the chat without raw stars', async ({ page }) => {
  const [bot] = await (await page.request.get('/api/bots')).json();
  const now = Date.now();
  const messages = [
    { id: 1, botId: bot.id, role: 'user', text: 'Ist das richtig?', at: now - 60000, status: 'done' },
    { id: 2, botId: bot.id, role: 'bot', text: 'Fast:\n\n*Yesterday I **went** to the cinema and was happy.*\n\n- *We watched a film **next week.***', at: now - 30000, status: 'done' },
  ];
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue());
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#chatColumn em strong')).toHaveText(['went', 'next week.']);
  await expect(page.locator('#chatColumn')).not.toContainText('*');
});
