import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { orbiCall, runAsOrbi } from './helpers/orbi.js';

// The line that confirms a price watch names article, shop, price and limit: a narrow window wraps it
// instead of cutting it off. Shots go to WATCH_LINE_SHOTS.

test.describe.configure({ mode: 'serial', timeout: 120_000 });

const shot = name => {
  const dir = process.env.WATCH_LINE_SHOTS;
  if (!dir) return test.info().outputPath(name);
  mkdirSync(dir, { recursive: true });
  return join(dir, name);
};
const TEXT = 'A Light in the Attic bei books.toscrape.com: heute 51,77 GBP, Meldung bei 30,00 GBP oder weniger';

let bot;
const idle = request => expect.poll(async () => (await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).working, { timeout: 60000 }).toBeFalsy();
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  [bot] = await (await request.get('/api/bots')).json();
  await idle(request);
  await request.delete(`/api/bots/${bot.id}/messages`);
});
test.afterAll(async ({ request }) => {
  await request.put('/api/settings', { data: { theme: 'dark' } });
  await idle(request);
  expect((await request.delete(`/api/bots/${bot.id}/messages`)).status()).toBe(200);
});

test('a status line is shown whole, also in a narrow window', async ({ request, page }) => {
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await runAsOrbi(request, [orbiCall('show', { card: { type: 'line', icon: 'bell', title: 'Beobachtung läuft', text: TEXT } }), 'echo END'].join('\n'));
  const line = page.locator('.chat-system', { hasText: 'Beobachtung läuft' }).last();
  await expect(line).toContainText(TEXT);
  for (const theme of ['light', 'dark']) {
    await request.put('/api/settings', { data: { theme } });
    await page.emulateMedia({ colorScheme: theme });
    await page.setViewportSize({ width: 390, height: 700 });
    await page.reload();
    await expect(line).toContainText(TEXT);
    expect(await line.locator('em').evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot(`watch-line-${theme}.png`) });
  }
});
