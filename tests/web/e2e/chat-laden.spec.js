import { expect, test } from '@playwright/test';

// User test step 8, bundle "chat-laden": what the chat shows while it loads, and where it stays while more loads in.
// Messages are mocked; the live stream is replaced, so nothing real arrives in between.

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  if (!bots.length) await request.post('/api/bots', { data: { name: 'Orbi' } });
});

const gate = () => { let open; const shut = new Promise(resolve => { open = resolve; }); return { shut, open }; };
const quietStream = page => page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
const firstBot = async page => (await (await page.request.get('/api/bots')).json())[0];
const mockMessages = (page, bot, latest, older = []) => page.route(url => url.pathname === `/api/bots/${bot.id}/messages`, route => {
  if (route.request().method() !== 'GET') return route.continue();
  return route.fulfill({ json: new URL(route.request().url()).searchParams.get('before') ? older : latest });
});

test('a slow server shows "loading", not the first-start page, while its Orbis are on the way (W10)', async ({ page }) => {
  const state = gate();
  await page.route(url => url.pathname === '/api/state', async route => { await state.shut; await route.continue(); });
  await page.goto('/', { waitUntil: 'domcontentloaded' });
  await expect(page.locator('#chatColumn .chat-loading')).toHaveText('Wird geladen …');
  await page.waitForTimeout(400); // the old page showed the first-start text at once
  await expect(page.getByText('Ersten Orbi anlegen')).toHaveCount(0);
  await expect(page.getByText('Dein Team. Deine Regeln.')).toHaveCount(0);
  await expect(page.locator('#sbEmpty')).toBeHidden();
  await expect(page.locator('#chatInput')).toHaveAttribute('placeholder', 'Wird geladen …');
  await page.evaluate(() => document.documentElement.classList.add('ob-clear')); // what shows once the start curtain's 15 s safety timer lifts it
  await page.screenshot({ path: test.info().outputPath('loading-chats.png') });
  state.open();
  await expect(page.locator('#chatInput')).toHaveAttribute('placeholder', /^Nachricht an /); // the main Orbi's chat is open
  await expect(page.getByText('Ersten Orbi anlegen')).toHaveCount(0);
});

test('a slow start shows a ring on the curtain, not an empty window, and it leaves with the curtain', async ({ page }) => {
  const settings = gate();
  await page.route(url => ['/api/settings', '/api/state'].includes(url.pathname), async route => { await settings.shut; await route.continue(); });
  await page.goto('/', { waitUntil: 'domcontentloaded' });
  const ring = () => page.evaluate(() => { const ring = getComputedStyle(document.body, '::before'); return ring.content === 'none' ? null : Number(ring.opacity); });
  await expect.poll(ring, { timeout: 5000 }).toBe(1);
  await page.screenshot({ path: test.info().outputPath('slow-start.png') });
  settings.open();
  await expect.poll(ring, { timeout: 10_000 }).toBe(null);
});

test('pictures that finish loading above the reading spot do not push it down (W7)', async ({ page }) => {
  const bot = await firstBot(page), now = Date.now();
  const message = (id, extra = {}) => ({ id, botId: bot.id, role: id % 2 ? 'bot' : 'user', status: 'done', at: now - (2000 - id) * 60000, text: `Nachricht ${id}: ein Satz, damit der Verlauf lang wird.`, ...extra });
  const picture = id => ({ attachments: [{ id: `bild${id}`, name: `bild${id}.png`, mediaType: 'image/png', size: 4000 }] });
  const latest = Array.from({ length: 200 }, (_, i) => message(1001 + i));
  const older = Array.from({ length: 200 }, (_, i) => message(801 + i, [990, 992, 994].includes(801 + i) ? picture(801 + i) : {}));
  const pictures = gate();
  const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="440" height="276"><rect width="440" height="276" fill="#8ab"/></svg>';
  await page.route(url => url.pathname.startsWith('/api/attachments/bild'), async route => { await pictures.shut; await route.fulfill({ body: svg, contentType: 'image/svg+xml' }); });
  await quietStream(page);
  await mockMessages(page, bot, latest, older);
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('.chat-bubble', { hasText: 'Nachricht 1200:' })).toBeVisible();
  await page.waitForTimeout(300);
  await page.evaluate(() => { const feed = document.querySelector('#chatFeed'); feed.dispatchEvent(new Event('wheel')); feed.scrollTop = 0; feed.dispatchEvent(new Event('scroll')); });
  const anchor = page.locator('[data-message-id="1001"]');
  await expect(page.locator('[data-message-id="1000"]')).toBeAttached(); // the older page is in, its pictures just above the screen
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  const before = await anchor.evaluate(el => el.getBoundingClientRect().top);
  pictures.open();
  await expect.poll(() => page.locator('.chat-media img').evaluateAll(images => images.filter(img => img.complete && img.naturalHeight > 0).length)).toBe(3);
  // Measured after a frame was painted: the chat moves the spot back between layout and paint, which a frame callback comes before.
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => setTimeout(() => requestAnimationFrame(() => setTimeout(resolve))))));
  const after = await anchor.evaluate(el => el.getBoundingClientRect().top);
  expect(Math.abs(after - before)).toBeLessThan(2); // three pictures of 138 px used to push it down by about 400 px
});

test('the greeting of a new Orbi keeps the first suggestions under it until the user writes (W14)', async ({ page }) => {
  const bot = await firstBot(page), at = Date.now();
  const greeting = { id: 1, botId: bot.id, role: 'bot', status: 'done', at, text: 'Hi! Schick mir einfach, was du brauchst, dann leg ich los.' };
  let shown = [greeting];
  await quietStream(page);
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages`, route => route.request().method() === 'GET' ? route.fulfill({ json: shown }) : route.continue());
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('.chat-bubble', { hasText: 'Schick mir einfach' })).toBeVisible();
  const steps = page.locator('#chatColumn .chat-first-steps [data-suggestion]');
  await expect(steps).toHaveText(['Was kannst du?', 'Wie wird morgen das Wetter?']);
  await page.screenshot({ path: test.info().outputPath('greeting-suggestions.png') });

  shown = [greeting, { id: 2, botId: bot.id, role: 'user', status: 'done', at: at + 1000, text: 'Hallo' }];
  await page.reload();
  await expect(page.locator('.chat-bubble', { hasText: 'Hallo' })).toBeVisible();
  await expect(page.locator('#chatColumn [data-suggestion]')).toHaveCount(0); // once the user wrote, the chat is theirs

  shown = [{ id: 3, botId: bot.id, role: 'routine', status: 'done', at, text: 'Morgenbericht: los' }, { ...greeting, id: 4, text: 'Hier ist der Morgenbericht.' }];
  await page.reload();
  await expect(page.locator('.chat-bubble', { hasText: 'Hier ist der Morgenbericht.' })).toBeVisible();
  await expect(page.locator('#chatColumn [data-suggestion]')).toHaveCount(0); // a chat of routine reports is not a new chat
});
