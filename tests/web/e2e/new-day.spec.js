import { expect, test } from '@playwright/test';

// A chat that stays open over midnight (the window of the Mac app): "Heute" and "Morgen" move on without a new message.
test.use({ timezoneId: 'Europe/Berlin' });

test('the day above the messages and on the calendar card move on at midnight', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true, language: 'de' } });
  const [bot] = await (await request.get('/api/bots')).json();
  const time = new Date('2026-12-31T23:59:00+01:00');
  const card = { kind: 'block', v: 1, rev: 1, type: 'calendar', items: [{ date: '2027-01-01', from: '11:00', title: 'Brunch' }] };
  const message = { id: 8801, botId: bot.id, role: 'bot', msgKind: 'final', status: 'done', at: time.getTime() - 60_000, text: 'Morgen steht das an.', card };
  await page.clock.install({ time });
  await page.addInitScript(() => { window.EventSource = class { close() {} }; });
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => (route.request().method() === 'GET' ? route.fulfill({ json: [message] }) : route.continue()));
  await page.goto(`/#bot=${bot.id}`);
  const above = page.locator('#chatColumn .chat-time').first(), heading = page.locator('#chatColumn .blk-cal .blk-who > div > b');
  await expect(above).toHaveText('Heute');
  await expect(heading).toHaveText('Morgen');
  await page.clock.fastForward('02:00');
  await expect(above).toHaveText('Gestern');
  await expect(heading).toHaveText('Heute');
});
