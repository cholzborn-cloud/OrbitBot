import { expect, test } from '@playwright/test';

// W8 (step 8 user test): a chat with new messages has a blue dot, the same for one as for many, and the
// browser tab title shows the total ("(3) OrbitBot …"), also for the open chat while the tab is in the background.
// The live stream is replaced by one this test pushes into; the Orbi list starts with nothing unread.
const SHOT = process.env.E2E_SHOT_DIR || '';
const BASE = 'OrbitBot · Dein Team aus Orbis';

let bots = [];
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  bots = await (await request.get('/api/bots')).json();
  for (const name of ['Planer', 'Produkt']) {
    if (bots.length >= 3) break;
    await request.post('/api/bots', { data: { name } });
    bots = await (await request.get('/api/bots')).json();
  }
});

const push = (page, botId, id, unread) => page.evaluate(({ botId, id, unread }) => {
  const message = { id, botId, role: 'bot', status: 'done', at: Date.now(), text: `Fertig ${id}` };
  window.__stream.onmessage({ data: JSON.stringify({ type: 'message', message, bot: { id: botId, working: false, unread } }), lastEventId: String(id) });
}, { botId, id, unread });

test('the sidebar dot stays a plain dot however many messages wait, and the tab title shows the total', async ({ page }) => {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  const current = bots.find(bot => bot.primary) || bots[0];
  const [planer, produkt] = bots.filter(bot => bot.id !== current.id);
  await page.addInitScript(() => {
    window.EventSource = class { constructor() { window.__stream = this; } close() {} };
  });
  await page.route(url => url.pathname === '/api/bots', async route => {
    if (route.request().method() !== 'GET') return route.continue();
    const list = await (await route.fetch()).json();
    return route.fulfill({ json: list.map(bot => ({ ...bot, unread: 0, working: false })) });
  });
  // The snapshot a resync loads (GET /api/state): nothing unread unless a step below says so.
  let snapshotUnread = {};
  await page.route(url => url.pathname === '/api/state', async route => {
    const state = await (await route.fetch()).json();
    return route.fulfill({ json: { ...state, bots: state.bots.map(bot => ({ ...bot, unread: snapshotUnread[bot.id] ?? 0, working: false })) } });
  });
  const reads = [];
  await page.route(url => /^\/api\/bots\/[^/]+\/read$/.test(url.pathname), route => {
    reads.push(route.request().url().split('/').at(-2));
    return route.fulfill({ json: { ok: true } });
  });
  await page.goto(`/#bot=${current.id}`);
  const dot = bot => page.locator(`#sidebar [data-key="bot:${bot.id}"] .sb-dot`);
  await expect(page.locator(`#sidebar [data-key="bot:${planer.id}"]`)).toBeVisible();
  await expect(page).toHaveTitle(BASE);

  // One new message: the plain dot, no number.
  await push(page, planer.id, 9001, 1);
  await expect(dot(planer)).toHaveCount(1);
  await expect(dot(planer)).toHaveText('');
  // Its row may still glide to its new place in the list, so only its size and its place in the row count.
  const shape = async () => { const { width, height, x } = await dot(planer).boundingBox(); return { width, height, x }; };
  const one = await shape();
  await expect(page).toHaveTitle(`(1) ${BASE}`);

  // Three: the same dot, no number in it; only its label says how many.
  await push(page, planer.id, 9002, 2);
  await push(page, planer.id, 9003, 3);
  await expect(dot(planer)).toHaveText('');
  await expect(dot(planer)).toHaveAttribute('aria-label', '3 neue Nachrichten');
  expect(await shape()).toEqual(one);
  await push(page, produkt.id, 9004, 1);
  await expect(page).toHaveTitle(`(4) ${BASE}`);
  if (SHOT) await page.locator('#sidebar').screenshot({ path: `${SHOT}/w8-punkt.png` });

  // The tab is in the background: an answer in the open chat counts too, and is read once the tab is back.
  await page.evaluate(() => Object.defineProperty(document, 'hidden', { configurable: true, get: () => true }));
  await push(page, current.id, 9005, 1);
  await expect(page).toHaveTitle(`(5) ${BASE}`);
  expect(reads).not.toContain(current.id);
  await page.evaluate(() => { Object.defineProperty(document, 'hidden', { configurable: true, get: () => false }); document.dispatchEvent(new Event('visibilitychange')); });
  await expect.poll(() => reads).toContain(current.id);
  await expect(page).toHaveTitle(`(4) ${BASE}`);

  // Opening the chat reads it (the server answers with the Orbi at 0): its number leaves the dot and the title.
  await page.locator(`#sidebar [data-key="bot:${planer.id}"]`).click();
  await expect.poll(() => reads).toContain(planer.id);
  await page.evaluate(id => window.__stream.onmessage({ data: JSON.stringify({ type: 'bot', bot: { id, unread: 0 } }), lastEventId: '9006' }), planer.id);
  await expect(page).toHaveTitle(`(1) ${BASE}`);
  await expect(dot(planer)).toHaveCount(0);
  // Back in another chat Planer still has no dot: its count really went to 0, it was not only hidden as the open chat.
  await page.locator(`#sidebar [data-key="bot:${current.id}"]`).click();
  await expect(page.locator(`#sidebar [data-key="bot:${current.id}"]`)).toHaveAttribute('aria-current', /.+/);
  await expect(dot(planer)).toHaveCount(0);
  await expect(dot(produkt)).toHaveCount(1);

  // The server could not replay what was missed (restart, deploy) and says resync. Its snapshot counts two messages in
  // the open chat; that chat is on screen, so they are read: POST …/read, and the title keeps only Produkt's one.
  snapshotUnread = { [current.id]: 2, [produkt.id]: 1 };
  reads.length = 0;
  await page.evaluate(() => window.__stream.onmessage({ data: JSON.stringify({ type: 'resync' }) }));
  await expect.poll(() => reads).toContain(current.id);
  await expect(page).toHaveTitle(`(1) ${BASE}`);
  await expect(dot(produkt)).toHaveCount(1);
  expect(errors).toEqual([]);
});
