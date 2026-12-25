import { expect, test } from '@playwright/test';
import { CARDS } from './helpers/cards.js';

// Small chat findings: why a file was refused is readable, a price on the map and a card's words are whole.

let bot;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, language: 'de' } });
  bot = await (await request.post('/api/bots', { data: { name: 'Klein', harness: 'claude' } })).json();
});
test.afterAll(async ({ request }) => { if (bot) await request.delete(`/api/bots/${bot.id}`); });

const message = (id, card) => ({ id, botId: bot.id, role: 'bot', text: '', card, error: false, attachments: [], reactions: [], createdAt: Date.now() - 100000 + id });
const show = async (page, messages) => {
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages`, route => route.fulfill({ json: messages }));
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
};
const whole = locator => locator.evaluate(el => el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight + 1);

test('an empty and a too large file say why, in whole', async ({ page }) => {
  const uploads = [];
  page.on('request', request => { if (request.url().includes('/attachments?')) uploads.push(request.url()); });
  await show(page, []);
  await page.locator('input[type="file"]').first().setInputFiles([
    { name: 'leer.txt', mimeType: 'text/plain', buffer: Buffer.alloc(0) },
    { name: 'gross.bin', mimeType: 'application/octet-stream', buffer: Buffer.alloc(26 * 1024 * 1024) },
  ]);
  const why = page.locator('.chat-attachment[data-invalid="true"] .chat-attachment__size');
  await expect(why).toHaveText(['Die Datei ist leer.', 'Die Datei ist größer als 25 MB.']);
  for (const line of await why.all()) expect(await whole(line)).toBe(true);
  // Both lines stay inside their chip.
  for (const chip of await page.locator('.chat-attachment[data-invalid="true"]').all()) expect(await chip.evaluate(el => el.scrollHeight <= el.clientHeight + 1)).toBe(true);
  expect(uploads).toEqual([]);
});

test('hotel card on the map: a three-digit price with cents is whole', async ({ page }) => {
  const items = [{ ...CARDS.hotels.items[0], price: '129,50 €', total: '906,50 €' }, { ...CARDS.hotels.items[1], price: '54 €' }];
  await show(page, [message(940001, { kind: 'block', v: 1, ...CARDS.hotels, items })]);
  const lines = page.locator('.blk--hotels .mv-card--text .mv-card__text > *');
  await expect(lines.first()).toBeVisible();
  for (const line of await lines.all()) if (await line.isVisible()) expect(await whole(line), `${await line.textContent()} ${await line.evaluate(el => `${el.scrollWidth}/${el.clientWidth} ${el.className}`)}`).toBe(true);
});

test('batch card: the inner spacing of the other cards, "Pflicht" wraps flush', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 800 });
  const item = { n: 1, reason: 'veroeffentlichen', text: 'Die Seite veröffentlichen', detail: null, status: 'pending' };
  await show(page, [message(940002, { kind: 'batch', approvalId: 5, status: 'pending', origin: 'user', expiresAt: null, items: [item], questions: [{ question: 'Welcher Tag?', options: ['Montag'], allowSkip: false }] })]);
  const card = page.locator('.batch-card');
  await expect(card).toBeVisible();
  expect(await card.evaluate(el => getComputedStyle(el).padding)).toBe('16px 16px 14px 18px');
  const need = card.locator('.batch-card__need');
  expect(await need.evaluate(el => getComputedStyle(el).marginLeft)).toBe('0px');
  await expect(card.locator('.batch-card__ask')).toHaveText('Welcher Tag? Pflicht');
});
