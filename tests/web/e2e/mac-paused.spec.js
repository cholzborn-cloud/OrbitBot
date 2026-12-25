import { test, expect } from '@playwright/test';

test.use({ locale: 'de-DE' });

test('the panel says that the access to the Mac is paused, and how it goes on', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } }); // a new installation would show the first-run setup
  const bots = await (await request.get('/api/bots')).json();
  const bot = bots[0] || await (await request.post('/api/bots', { data: { name: 'Mira' } })).json();
  await page.route(url => url.pathname === '/api/mac', route => route.fulfill({ json: { connected: true, paused: true, name: null, version: null, since: '2026-12-25T08:00:00Z' } }));
  await page.goto(`/#bot=${bot.id}`);
  await page.locator('#pill').click();
  await expect(page.locator('#orbisMacText')).toHaveText('Mac-Zugriff ist pausiert', { timeout: 10000 });
  await expect(page.locator('#orbisMacHelp')).toHaveText('Schalte ihn auf deinem Mac im OrbitBot-Menü wieder ein.');
  await expect(page.locator('#orbisMacDot')).toHaveClass(/off/);
  await page.locator('#orbisMacRow').scrollIntoViewIfNeeded();
  await page.screenshot({ path: test.info().outputPath('mac-paused.png'), animations: 'disabled' });
});
