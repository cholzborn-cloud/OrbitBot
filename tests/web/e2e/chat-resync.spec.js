import { expect, test } from '@playwright/test';
import { orbiCall, runAsOrbi } from './helpers/orbi.js';

// The first open of the page resyncs the open chat once (core/app.js startEvents): it reads the message list again.
// An Orbi that answers right then (a fast one, or a slow machine) delivers its message through the live stream while that
// list is still on its way; the older list must not wipe the message out (chat.js resyncChat). Earlier this lost an
// approval card or a `say` line now and then, and a test that waited for it timed out.
test('a message that arrives while the resync list is on its way stays in the chat', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const [bot] = await (await request.get('/api/bots')).json();
  await request.delete(`/api/bots/${bot.id}/messages`);
  let reads = 0, release, held;
  const gate = new Promise(resolve => { release = resolve; });
  const heldRead = new Promise(resolve => { held = resolve; });
  // The first plain read is the page's own load. Every later one (the resync) is answered with the list as it is NOW, but
  // only after the test lets it go: the stale list arrives late.
  await page.route(`**/api/bots/${bot.id}/messages*`, async route => {
    const url = new URL(route.request().url());
    if (route.request().method() !== 'GET' || url.search || ++reads < 2) return route.fallback(); // the sidebar previews read with ?limit=
    const response = await route.fetch();
    held();
    await gate;
    return route.fulfill({ response });
  });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await heldRead; // the resync has its (empty) list and waits
  const text = 'Diese Zeile kam, als die Liste noch unterwegs war.';
  await runAsOrbi(request, [orbiCall('say', { text, final: true }), 'echo END'].join('\n'));
  await expect(page.locator('#chatColumn')).toContainText(text);
  release(); // the old list arrives now
  await page.waitForTimeout(800);
  await expect(page.locator('#chatColumn')).toContainText(text);
});

// The live stream can open while the chat is still being read for the first time: what was said between that read and the
// stream is in neither, so the chat is read once more.
test('a message said before the live stream opened, while the chat was still loading, is shown', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const [bot] = await (await request.get('/api/bots')).json();
  await request.delete(`/api/bots/${bot.id}/messages`);
  let reads = 0, sendList, openStream, listRead;
  const list = new Promise(resolve => { sendList = resolve; });
  const stream = new Promise(resolve => { openStream = resolve; });
  const read = new Promise(resolve => { listRead = resolve; });
  await page.route(`**/api/bots/${bot.id}/messages*`, async route => {
    const url = new URL(route.request().url());
    if (route.request().method() !== 'GET' || url.search || ++reads > 1) return route.fallback();
    const response = await route.fetch();
    listRead();
    await list;
    return route.fulfill({ response });
  });
  await page.route('**/api/events', async route => { await stream; return route.fallback(); });
  await page.addInitScript(() => { window.addEventListener('orbit:resync', () => { window.__resynced = true; }); });
  await page.goto(`/#bot=${bot.id}`);
  await read; // the chat has its (empty) list on the way
  const text = 'Diese Zeile kam vor dem Live-Strom.';
  await runAsOrbi(request, [orbiCall('say', { text, final: true }), 'echo END'].join('\n'));
  await expect.poll(async () => JSON.stringify(await (await request.get(`/api/bots/${bot.id}/messages`)).json())).toContain(text);
  openStream();
  await expect.poll(() => page.evaluate(() => window.__resynced)).toBe(true);
  sendList();
  await expect(page.locator('#chatColumn')).toContainText(text);
});

// Older pages that were loaded stay after a resync (a tab that was in the background, a server restart): the reader keeps
// the place. 450 mocked messages; the page is 200.
async function longChat(page, request) {
  await request.put('/api/settings', { data: { setupDone: true } });
  const [bot] = await (await request.get('/api/bots')).json();
  const now = Date.now();
  const state = { rows: Array.from({ length: 450 }, (_, i) => ({ id: i + 1, botId: bot.id, role: i % 2 ? 'bot' : 'user', text: `Zeile ${i + 1}`, at: now - (450 - i) * 1000, status: 'done' })), reads: 0, failOlder: false };
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages`, route => {
    const url = new URL(route.request().url());
    if (route.request().method() !== 'GET') return route.fallback();
    const before = Number(url.searchParams.get('before') || Infinity), limit = Number(url.searchParams.get('limit') || 200);
    if (state.failOlder && url.searchParams.has('before')) return route.fulfill({ status: 500, json: { error: 'x' } });
    state.reads += 1;
    return route.fulfill({ json: state.rows.filter(row => row.id < before).slice(-limit) });
  });
  await page.addInitScript(() => { window.__resyncs = 0; window.addEventListener('orbit:resync', () => { window.__resyncs += 1; }); });
  await page.goto(`/#bot=${bot.id}`);
  await expect.poll(() => page.evaluate(() => window.__resyncs)).toBeGreaterThan(0);
  await expect(page.locator('#chatColumn [data-message-id="450"]')).toBeVisible();
  // Without scrolling to the button first: at the top the chat loads the older page by itself, and on a slow machine that
  // took the button away while the click was still waiting for it.
  await page.locator('#chatColumn [data-load-more]').dispatchEvent('click');
  await expect(page.locator('#chatColumn [data-message-id="51"]')).toHaveCount(1);
  return state;
}
const row = (page, id) => page.locator(`#chatColumn [data-message-id="${id}"]`);
const offset = (page, id) => row(page, id).evaluate(el => Math.round(el.getBoundingClientRect().top - document.querySelector('#chatFeed').getBoundingClientRect().top));
const resyncNow = async (page, state) => {
  const before = state.reads;
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:resync')));
  await expect.poll(() => state.reads).toBeGreaterThan(before);
  await page.waitForTimeout(500);
};

test('older messages that were loaded stay after a resync, at the same place', async ({ page, request }) => {
  const state = await longChat(page, request);
  await page.locator('#chatFeed').hover();
  await page.mouse.wheel(0, -200); // the reader's own scroll: the chat notes the place
  await row(page, 120).evaluate(el => el.scrollIntoView({ block: 'start' }));
  await page.waitForTimeout(600);
  const before = await offset(page, 120);
  await resyncNow(page, state);
  await expect(row(page, 120)).toHaveCount(1);
  await expect(row(page, 450)).toHaveCount(1);
  expect(Math.abs(await offset(page, 120) - before)).toBeLessThanOrEqual(3);
});

test('a failed older page keeps the old list; a cleared chat and a gap still replace it', async ({ page, request }) => {
  const state = await longChat(page, request);
  state.failOlder = true;
  await resyncNow(page, state);
  await expect(row(page, 60)).toHaveCount(1);
  state.failOlder = false;
  state.rows = [];
  await resyncNow(page, state);
  await expect(page.locator('#chatColumn [data-message-id]')).toHaveCount(0);
});
