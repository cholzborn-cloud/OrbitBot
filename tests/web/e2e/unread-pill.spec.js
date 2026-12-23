import { expect, test } from '@playwright/test';

// The round button back to the end of the chat (chat plan D22): there while the end is out of sight, new messages turn it into
// "↓ N neue Nachrichten".
// The chat's messages are mocked and the live stream is replaced by one this test pushes into.

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  if (!bots.length) await request.post('/api/bots', { data: { name: 'Orbi' } });
});

async function open(page) {
  const [bot] = await (await page.request.get('/api/bots')).json();
  const now = Date.now();
  const messages = Array.from({ length: 40 }, (_, index) => ({
    id: index + 1, botId: bot.id, role: index % 2 ? 'bot' : 'user', status: 'done', at: now - (60 - index) * 60000,
    text: `Nachricht ${index + 1}: ein etwas längerer Satz, damit der Verlauf lang genug zum Scrollen wird.`,
  }));
  await page.addInitScript(() => {
    window.EventSource = class { constructor() { window.__stream = this; } close() {} };
  });
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue());
  await page.goto('/');
  await expect(page.locator('.chat-bubble', { hasText: 'Nachricht 40:' })).toBeVisible();
  return { bot, now };
}

const push = (page, bot, id, text) => page.evaluate(({ bot, id, text }) => {
  const message = { id, botId: bot.id, role: 'bot', status: 'done', at: Date.now(), text };
  window.__stream.onmessage({ data: JSON.stringify({ type: 'message', message, bot: { id: bot.id, working: false } }), lastEventId: String(id) });
}, { bot, id, text });

// A smooth scroll to the newest message may still run (it would pull the feed back down): wait until the feed stands still, then scroll like a person.
const scrollFeed = async (page, top) => {
  const position = () => page.evaluate(() => document.querySelector('#chatFeed').scrollTop);
  for (let still = 0, last = -1; still < 3; await page.waitForTimeout(100)) { const now = await position(); still = now === last ? still + 1 : 0; last = now; }
  await page.evaluate(top => { const feed = document.querySelector('#chatFeed'); feed.scrollTop = top === 'bottom' ? feed.scrollHeight : top; feed.dispatchEvent(new Event('wheel')); feed.dispatchEvent(new Event('scroll')); }, top);
};

test('scrolled up: the pill counts new messages, a click glides to the first one and hides it', async ({ page }) => {
  const { bot } = await open(page);
  const pill = page.locator('.unread-pill');
  await expect(pill).toHaveAttribute('data-open', 'false');
  await scrollFeed(page, 0);
  await expect(pill).toHaveAttribute('data-open', 'true');
  await expect(pill.getByRole('button', { name: 'Zum Ende des Chats' })).toBeVisible();
  await push(page, bot, 101, 'Erste neue Antwort');
  await expect(pill).toHaveAttribute('data-open', 'true');
  await expect(pill).toContainText('1 neue Nachricht');
  await expect(pill).not.toContainText('Nachrichten');
  await push(page, bot, 102, 'Zweite neue Antwort');
  await push(page, bot, 103, 'Dritte neue Antwort');
  await expect(pill).toContainText('3 neue Nachrichten');
  await page.screenshot({ path: test.info().outputPath('unread-pill.png') });
  await pill.locator('[data-unread-jump]').click();
  await expect(pill).toHaveAttribute('data-open', 'false');
  await expect(page.locator('.chat-bubble', { hasText: 'Erste neue Antwort' })).toBeInViewport();
});

test('at the end nothing shows, and the arrow leads back there', async ({ page }) => {
  const { bot } = await open(page);
  const pill = page.locator('.unread-pill');
  await push(page, bot, 101, 'Unten neu');
  await expect(page.locator('.chat-bubble', { hasText: 'Unten neu' })).toBeVisible();
  await expect(pill).toHaveAttribute('data-open', 'false');
  await scrollFeed(page, 0);
  await expect(pill).toHaveAttribute('data-open', 'true');
  await pill.locator('[data-unread-jump]').click();
  await expect(pill).toHaveAttribute('data-open', 'false');
  const distance = () => page.evaluate(() => { const feed = document.querySelector('#chatFeed'); return Math.round(feed.scrollHeight - feed.scrollTop - feed.clientHeight); });
  await expect.poll(distance).toBeLessThan(2);
  await push(page, bot, 102, 'Wieder unten neu'); // the feed follows again, to the very end
  await expect(page.locator('.chat-bubble', { hasText: 'Wieder unten neu' })).toBeInViewport();
  await expect.poll(distance).toBeLessThan(2);
});

test('scrolling to the bottom by hand hides the pill', async ({ page }) => {
  const { bot } = await open(page);
  const pill = page.locator('.unread-pill');
  await scrollFeed(page, 0);
  await push(page, bot, 101, 'Neu oben');
  await expect(pill).toHaveAttribute('data-open', 'true');
  await scrollFeed(page, 'bottom');
  await expect(pill).toHaveAttribute('data-open', 'false');
});
