import { expect, test } from '@playwright/test';
import { CARDS } from './helpers/cards.js';
import { orbiCall, readPages, runAsOrbi } from './helpers/orbi.js';
import { shot } from './helpers/shots.js';

// A card's request goes only to the chat the card is in. Its dialog stays open while ⌘K opens another chat; Send must
// then refuse instead of writing to the chat that is open now. A product page, whose Buy sends at once (ADR 31), stands in
// the place of the chat and leaves with it.

test.describe.configure({ mode: 'serial' });

let first, second;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  [first] = await (await request.get('/api/bots')).json();
  second = await (await request.post('/api/bots', { data: { name: 'Zweitorbi', harness: 'codex' } })).json();
});
test.afterAll(async ({ request }) => { if (second) await request.delete(`/api/bots/${second.id}`); });

const ask = page => page.locator('.modal.open:not([inert]) .blk-ask');
const liveDialog = page => page.locator('.modal.open:not([inert]) .blk-dialog');
const userTexts = async (request, bot) => (await (await request.get(`/api/bots/${bot.id}/messages`)).json()).filter(m => m.role === 'user').map(m => m.text);
async function switchWithSearch(page, name) {
  await page.keyboard.press('ControlOrMeta+k');
  await page.locator('#globalSearchInput').fill(name);
  await page.locator('.search-hit', { hasText: name }).first().click();
  await expect(page).toHaveURL(new RegExp(`#bot=${second.id}$`));
  await expect(page.locator('.chat-loading')).toHaveCount(0);
}

test('a request dialog left open over a chat switch refuses to send to the other chat', async ({ page, request }) => {
  await request.delete(`/api/bots/${first.id}/messages`);
  expect(await runAsOrbi(request, [orbiCall('show', { card: CARDS.places, text: 'Orte' }), 'echo END'].join('\n'))).toMatch(/"shown":true/);
  await page.goto(`/#bot=${first.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.locator('.blk--places [data-open="0"]').last().click();
  await liveDialog(page).locator('[data-act="table"]').click();
  const text = `Fußweg zur Taberna ${Date.now()}`;
  await ask(page).locator('.blk-ask__wish input').fill(text);
  await switchWithSearch(page, second.name);
  await expect(ask(page)).toBeVisible(); // the dialog survived the switch
  await ask(page).locator('[data-act="send"]').click();
  await expect(ask(page).getByRole('alert')).toContainText('anderen Chat');
  await expect(ask(page).locator('.blk-ask__wish input')).toHaveValue(text); // nothing typed is lost
  await shot(page, 'card-request-other-chat');
  await page.waitForTimeout(500);
  expect((await userTexts(request, second)).join()).not.toContain(text);
  expect((await userTexts(request, first)).join()).not.toContain(text);
  await ask(page).locator('[data-close]').first().click();
  await expect(ask(page)).toHaveCount(0);
});

test('a product page leaves with its chat, so its Buy cannot buy in the other chat', async ({ page, request }) => {
  await request.delete(`/api/bots/${first.id}/messages`);
  expect(await runAsOrbi(request, [readPages(CARDS.products), orbiCall('show', { card: CARDS.products, text: 'Schuhe' }), 'echo END'].join('\n'))).toMatch(/"shown":true/);
  await page.goto(`/#bot=${first.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.locator('.blk--products [data-open="0"]').last().click();
  await expect(liveDialog(page)).toBeVisible();
  await switchWithSearch(page, second.name);
  await expect(page.locator('.pw')).toHaveCount(0);
  const bought = text => text.startsWith('Kauf Laufschuh 1 ');
  expect((await userTexts(request, second)).filter(bought)).toEqual([]);
  expect((await userTexts(request, first)).filter(bought)).toEqual([]);
});
