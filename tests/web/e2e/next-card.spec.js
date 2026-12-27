import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { orbiCall, readPages, runAsOrbi } from './helpers/orbi.js';

// The "how do we go on" card (`--next` on a result) and the product cards without a heading, against the real server.
// The Orbi is the fake `claude` running a script (helpers/orbi.js). With SHOTS_DIR set the spec saves screenshots.
test.describe.configure({ mode: 'serial' });

let bot;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, theme: 'light', language: 'de' } });
  [bot] = await (await request.get('/api/bots')).json();
  await request.delete(`/api/bots/${bot.id}/messages`);
});
test.afterAll(async ({ request }) => {
  await expect.poll(async () => (await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).working, { timeout: 60000 }).toBeFalsy();
  await request.delete(`/api/bots/${bot.id}/messages`);
});

const messages = async request => (await (await request.get(`/api/bots/${bot.id}/messages`)).json());
const shot = (page, name) => (process.env.SHOTS_DIR ? page.locator('.main').screenshot({ path: join(process.env.SHOTS_DIR, `${name}.png`) }) : null);
const products = () => ({ type: 'products', title: 'Für deine Mutter um die 40 €', items: [
  { name: 'Teekanne Gusseisen', shop: 'Otto', price: '39,95 €', url: 'https://example.com/teekanne', note: 'Hält lange warm.' },
  { name: 'Duftkerze Set', shop: 'Zalando', price: '34,99 €', url: 'https://example.com/kerze', note: 'Drei Düfte.' },
] });
const RESULT = 'Zwei Ideen um die 40 € für deine Mutter. Mein Tipp ist die Teekanne.';
const PLAN = ['Hier ist dein Lernplan für die Mathearbeit.', 'Woche 1: Terme umformen, jeden zweiten Tag zwanzig Minuten, am Freitag ein kurzer Selbsttest.', 'Woche 2: Gleichungen und Textaufgaben, die alten Hausaufgaben noch einmal rechnen.', 'Am Tag davor nur wiederholen, was noch wackelt, und früh schlafen.', 'Sag mir, welches Thema am meisten wackelt.'].join(' ');
const NEXT = { title: 'Womit soll ich weitermachen?', options: ['Übungsaufgaben dazu', 'Als Kalendereinträge anlegen'] };
const offer = () => [orbiCall('say', { text: PLAN, final: true, next: NEXT }), 'echo END'].join('\n');
const open = async page => {
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
};

for (const theme of ['light', 'dark']) {
  test(`the next card comes with the result (${theme}) @step7`, async ({ request, page }) => {
    await request.put('/api/settings', { data: { theme } });
    await request.delete(`/api/bots/${bot.id}/messages`);
    expect(await runAsOrbi(request, offer())).toContain('"next":"shown"');
    await open(page);
    const card = page.locator('.chat-question');
    await expect(card).toContainText(NEXT.title);
    await expect(card.locator('.approval-card, [data-approval-card]').first().or(card)).toBeVisible();
    await expect(card).toContainText('Übungsaufgaben dazu');
    await expect(page.locator('.sidebar, #sidebar').first()).not.toContainText(NEXT.title);
    await shot(page, `weiter-${theme}`);
  });

  test(`products come without a heading and without a next card (${theme}) @step7`, async ({ request, page }) => {
    await request.put('/api/settings', { data: { theme } });
    await request.delete(`/api/bots/${bot.id}/messages`);
    const out = await runAsOrbi(request, [readPages(products()), orbiCall('show', { card: products(), text: RESULT, next: NEXT }), 'echo END'].join('\n'));
    expect(out).toContain('"shown":true');
    expect(out).toContain('eigene Knöpfe');
    await open(page);
    const row = page.locator('.blk--products').last();
    await expect(row.locator('.blk-prod')).toHaveCount(2);
    await expect(row.locator('.blk-head')).toHaveCount(0);
    await expect(row.getByText('Für deine Mutter')).toHaveCount(0);
    await expect(row.locator('[role="list"], ul').first()).toHaveAttribute('aria-label', /Für deine Mutter um die 40 € · 2 Treffer/);
    await expect(page.locator('.chat-question')).toHaveCount(0);
    await shot(page, `produkte-${theme}`);
  });
}

test('writing on lets the card vanish without a trace @step7', async ({ request, page }) => {
  await request.delete(`/api/bots/${bot.id}/messages`);
  await runAsOrbi(request, offer());
  await open(page);
  await expect(page.locator('.chat-question')).toHaveCount(1);
  await request.post(`/api/bots/${bot.id}/messages`, { data: { text: 'Danke dir.' } });
  await expect(page.locator('.chat-question')).toHaveCount(0);
});

test('dismissing it wakes nobody @step7', async ({ request, page }) => {
  await request.delete(`/api/bots/${bot.id}/messages`);
  await runAsOrbi(request, offer());
  await open(page);
  const count = (await messages(request)).length;
  await page.locator('.chat-question .approval-card__dismiss').click();
  await expect(page.locator('.chat-question')).toHaveCount(0);
  await expect.poll(async () => (await messages(request)).find(m => m.card?.next)?.card.skipped).toBe(true);
  await page.waitForTimeout(1500);
  expect((await messages(request)).length).toBe(count);
  expect((await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).working).toBeFalsy();
  await page.reload();
  await expect(page.getByText('Lernplan für die Mathearbeit').first()).toBeVisible();
  await expect(page.locator('.chat-question')).toHaveCount(0);
});

test('a picked step is the next order @step7', async ({ request, page }) => {
  await request.delete(`/api/bots/${bot.id}/messages`);
  await runAsOrbi(request, offer());
  await open(page);
  await page.locator('.chat-question').getByText('Übungsaufgaben dazu').click();
  await page.locator('.chat-question').getByRole('button', { name: 'Senden' }).click();
  // The card shows the answer itself, so the list has no message of the user for it; the Orbi's turn runs on it.
  const answered = async () => (await messages(request)).find(m => m.card?.next)?.card;
  await expect.poll(async () => (await answered())?.picked).toBe(0);
  const order = (await answered()).answeredBy;
  expect(order).toBeGreaterThan(0);
  await expect.poll(async () => (await messages(request)).some(m => m.role === 'bot' && m.id > order)).toBe(true);
});
