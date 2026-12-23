import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { CARDS } from './helpers/cards.js';
import { orbiCall, runAsOrbi } from './helpers/orbi.js';

// A text under a card (Nutzertest W11): `botctl show … --text-after T` or a card's own `afterText` puts a text under that
// card; the chat shows the text above, the card, the text under it, then the next card. Shots go to AFTER_TEXT_SHOTS.

test.describe.configure({ mode: 'serial', timeout: 120_000 });

const shot = name => {
  const dir = process.env.AFTER_TEXT_SHOTS;
  if (!dir) return test.info().outputPath(name);
  mkdirSync(dir, { recursive: true });
  return join(dir, name);
};

let bot;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  [bot] = await (await request.get('/api/bots')).json();
  await expect.poll(async () => (await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).working, { timeout: 60000 }).toBeFalsy();
  await request.delete(`/api/bots/${bot.id}/messages`);
});
test.afterAll(async ({ request }) => {
  await request.put('/api/settings', { data: { theme: 'dark' } });
  // The German cards and status lines go too: other specs read the visible words of this chat (english.spec.js).
  await expect.poll(async () => (await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).working, { timeout: 60000 }).toBeFalsy();
  expect((await request.delete(`/api/bots/${bot.id}/messages`)).status()).toBe(200);
});

test('the text under a card comes right after that card, before the next one', async ({ request, page }) => {
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const out = await runAsOrbi(request, [
    // The first card brings its own text under it; the body's afterText goes under the last card of this show.
    orbiCall('show', { cards: [{ ...CARDS.grid, afterText: 'Otto ist am günstigsten.' }, CARDS.weather], text: 'Hier ist der Vergleich.', afterText: 'Nimm am Wochenende einen Schirm mit.' }),
    // A status line takes no text under it: it is said in the answer.
    orbiCall('show', { card: { type: 'line', icon: 'check', title: 'Fertig', text: 'Alles verglichen' }, afterText: 'nie gezeigt' }),
    // A text under a card that is not a text is refused.
    orbiCall('show', { card: { ...CARDS.grid, afterText: 3 }, text: 'x' }),
    'echo END',
  ].join('\n'));
  expect(out).toMatch(/"shown":true.* HTTP=200/);
  expect(out).toContain('--text-after wurde nicht gezeigt');
  expect(out).toMatch(/afterText muss ein Text sein.* HTTP=400/);

  const list = await (await request.get(`/api/bots/${bot.id}/messages`)).json();
  const stack = list.find(m => m.card?.kind === 'stack');
  expect(stack.card.cards.map(c => c.afterText)).toEqual(['Otto ist am günstigsten.', 'Nimm am Wochenende einen Schirm mit.']);

  // Live, in order: text above, grid, its text, weather, its text.
  const feed = page.locator('#chatFeed');
  const order = async () => feed.evaluate(root => [...root.querySelectorAll('.chat-bubble.bot, .blk[data-block]')].map(el => (el.matches('.blk') ? `card:${el.dataset.card ?? '0'}` : el.textContent.trim())));
  await expect.poll(order).toEqual(['Hier ist der Vergleich.', 'card:0', 'Otto ist am günstigsten.', 'card:1', 'Nimm am Wochenende einen Schirm mit.']);
  // The weather card keeps its index, so its buttons still find it after a reload.
  await page.reload();
  await expect.poll(order).toEqual(['Hier ist der Vergleich.', 'card:0', 'Otto ist am günstigsten.', 'card:1', 'Nimm am Wochenende einen Schirm mit.']);
  await expect(feed.getByText('nie gezeigt')).toHaveCount(0);

  const browser = page.context().browser().browserType().name();
  for (const theme of ['light', 'dark']) {
    await request.put('/api/settings', { data: { theme } });
    await page.emulateMedia({ colorScheme: theme });
    await page.reload();
    await expect.poll(order).toHaveLength(5);
    await page.setViewportSize({ width: 1200, height: 1400 });
    await page.waitForTimeout(500);
    await page.screenshot({ path: shot(`${browser}-after-text-${theme}.png`), fullPage: true });
  }
});

test('the text under a card keeps the keyboard focus when a new message redraws the chat', async ({ request, page }) => {
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const under = page.locator('#chatFeed [data-after-text] .chat-bubble').first();
  await expect(under).toHaveText('Otto ist am günstigsten.');
  await under.focus();
  await request.post(`/api/bots/${bot.id}/messages`, { data: { text: 'Danke' } });
  await expect(page.locator('#chatFeed')).toContainText('Danke');
  await expect.poll(() => page.evaluate(() => document.activeElement?.closest('[data-after-text]')?.textContent.trim() ?? null)).toBe('Otto ist am günstigsten.');
});

test('an empty text under a fix removes the old one; a status line names every text it drops; a wrong body afterText is refused', async ({ request }) => {
  await expect.poll(async () => (await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).working, { timeout: 60000 }).toBeFalsy();
  await request.delete(`/api/bots/${bot.id}/messages`);
  const line = { type: 'line', icon: 'check', title: 'Fertig', text: 'Alles verglichen' };
  const out = await runAsOrbi(request, [
    orbiCall('show', { card: CARDS.weather, text: 'Das Wetter morgen.', afterText: 'Nimm eine Jacke mit.' }),
    // The fix says "no text under it": the old text does not stay under the corrected card.
    orbiCall('show', { card: CARDS.weather, replace: true, afterText: '' }),
    // A line's own afterText field is dropped and said, like --text-after.
    orbiCall('show', { card: { ...line, afterText: 'nie gezeigt' } }),
    // Both texts dropped: the answer names both.
    orbiCall('show', { card: line, text: 'auch nie', afterText: 'nie gezeigt' }),
    // The body's afterText must be a text, like the card field.
    orbiCall('show', { card: CARDS.grid, text: 'Tabelle', afterText: 3 }),
    'echo END',
  ].join('\n'));
  const answers = out.split('\n').filter(text => text.includes('HTTP='));
  expect(answers).toHaveLength(5);
  expect(answers[1]).toMatch(/"shown":true.* HTTP=200/);
  expect(answers[2]).toContain('Eine Statuszeile hat keinen Text darunter; dein --text-after wurde nicht gezeigt.');
  expect(answers[3]).toContain('dein --text und dein --text-after wurden nicht gezeigt');
  expect(answers[4]).toMatch(/afterText muss ein Text sein.* HTTP=400/);

  const list = await (await request.get(`/api/bots/${bot.id}/messages`)).json();
  const weather = list.filter(m => m.card?.type === 'weather');
  expect(weather).toHaveLength(1);
  expect(weather[0].card.rev).toBeGreaterThan(1); // the fix took the card's place
  expect(weather[0].card).not.toHaveProperty('afterText');
  expect(list.some(m => m.card?.type === 'grid')).toBe(false);
});
