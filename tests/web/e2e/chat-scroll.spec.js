import { expect, test } from '@playwright/test';
import { CARDS } from './helpers/cards.js';

// A tap on a card never moves the chat: the card stays where it is while it redraws or grows, at the end of the chat and
// further up, and the next message still leads to the end when the reader was there. The messages are mocked and the live
// stream is replaced by one this test pushes into.
const week = { ...CARDS.weather, days: Array.from({ length: 10 }, (_, i) => ({ ...CARDS.weather.days[i % CARDS.weather.days.length], day: `Tag ${i + 1}` })) };
const line = i => ({ text: `Nachricht ${i}: ein etwas längerer Satz, damit der Verlauf lang genug zum Scrollen wird.` });

async function open(page, card, after) {
  await page.request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await page.request.get('/api/bots')).json();
  const bot = bots[0] || await (await page.request.post('/api/bots', { data: { name: 'Orbi' } })).json();
  const now = Date.now(), parts = [...Array.from({ length: 20 }, (_, i) => line(i)), { text: 'Karte', card: { kind: 'block', v: 1, ...card } }, ...Array.from({ length: after }, (_, i) => line(100 + i))];
  const messages = parts.map((part, index) => ({ id: index + 1, botId: bot.id, role: part.card || index % 2 ? 'bot' : 'user', status: 'done', at: now - (parts.length - index) * 60000, ...part }));
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue());
  await page.goto('/');
  await expect(page.locator('#chatColumn .blk')).toBeVisible();
  await still(page);
  return bot;
}
const push = (page, bot, id) => page.evaluate(({ bot, id }) => window.__stream.onmessage({ data: JSON.stringify({ type: 'message', message: { id, botId: bot.id, role: 'bot', status: 'done', at: Date.now(), text: `Neu ${id}: kurze Antwort` }, bot: { id: bot.id, working: false } }), lastEventId: String(id) }), { bot, id });
const distance = page => page.evaluate(() => { const feed = document.querySelector('#chatFeed'); return Math.round(feed.scrollHeight - feed.scrollTop - feed.clientHeight); });
/** Until nothing in the feed moves any more. */
const still = page => page.waitForFunction(() => {
  const feed = document.querySelector('#chatFeed'), now = `${feed.scrollTop}/${feed.scrollHeight}`, state = window.__still || { last: '', since: 0 };
  window.__still = state;
  if (now !== state.last || document.querySelector('#chatColumn').getAnimations({ subtree: true }).some(a => a.playState === 'running' && a.effect?.getTiming().iterations !== Infinity)) { state.last = now; state.since = performance.now(); return false; }
  if (performance.now() - state.since < 250) return false;
  window.__still = null; return true;
}, null, { timeout: 10000 });
/** Clicks like a person and gives the furthest the card's top edge got away from where it was, in any frame. */
async function tap(page, selector) {
  const button = page.locator(`#chatColumn ${selector}`).first(), box = await button.boundingBox();
  await page.evaluate(() => {
    const top = () => document.querySelector('#chatColumn .blk').getBoundingClientRect().top, from = top();
    window.__moved = 0; window.__tracking = true;
    (function look() { window.__moved = Math.max(window.__moved, Math.abs(top() - from)); if (window.__tracking) requestAnimationFrame(look); })();
  });
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down(); await page.mouse.up();
  await still(page);
  return page.evaluate(() => { window.__tracking = false; return Math.round(window.__moved); });
}
async function scrollUp(page, by) {
  const size = page.viewportSize();
  await page.mouse.move(size.width / 2, size.height / 2);
  for (let left = by; left > 0; left -= 100) await page.mouse.wheel(0, -100);
  await expect.poll(() => distance(page)).toBeGreaterThanOrEqual(Math.min(by, 400));
  await still(page);
}

test('at the end: another unit and a card that opens stay in place, the next message leads to the end', async ({ page }) => {
  const bot = await open(page, week, 0);
  expect(await tap(page, '[data-unit="F"]')).toBeLessThanOrEqual(1);
  expect(await distance(page)).toBeLessThan(2);
  expect(await tap(page, '[data-unit="C"]')).toBeLessThanOrEqual(1);
  await push(page, bot, 501); await still(page);
  await expect.poll(() => distance(page)).toBeLessThan(2); // WebKit: also after the words of the answer have settled
  expect(await tap(page, '[data-wxmore]')).toBeLessThanOrEqual(1); // it opens downwards
  expect(await distance(page)).toBeGreaterThan(100);
  await expect(page.locator('.unread-pill')).toHaveAttribute('data-open', 'true');
  await push(page, bot, 502); await still(page);
  await expect.poll(() => distance(page)).toBeLessThan(2);
  await expect(page.locator('.unread-pill')).toHaveAttribute('data-open', 'false');
});

test('further up: a tap moves nothing, and a new message leaves the reader where they are', async ({ page }) => {
  const bot = await open(page, week, 14);
  await scrollUp(page, 700);
  for (const selector of ['[data-unit="F"]', '[data-unit="C"]', '[data-wxmore]', '[data-wxmore]']) expect(await tap(page, selector), selector).toBeLessThanOrEqual(1);
  const top = () => page.evaluate(() => Math.round(document.querySelector('#chatColumn .blk').getBoundingClientRect().top)), before = await top();
  await push(page, bot, 501); await still(page);
  expect(Math.abs(await top() - before)).toBeLessThanOrEqual(1);
  await expect(page.locator('.unread-pill')).toContainText('1 neue Nachricht');
});

test('the cart pill that comes keeps the end of the chat in sight, and leaves the reader further up where they are', async ({ page }) => {
  const item = { name: 'Sony WH-CH720N', shop: 'Otto', price: '59,00 €', url: 'https://www.otto.de/p/a-1', note: 'Leicht und bequem.' };
  const card = { type: 'products', rev: 1, title: 'Kopfhörer', items: [item, { ...item, name: 'JBL Tune', url: 'https://www.otto.de/p/a-2' }] };
  let lines = [];
  const view = () => ({ items: lines, total: '59,00 €' });
  await page.route('**/api/bots/*/cart', route => { if (route.request().method() === 'POST') lines = [{ id: 'c1', name: item.name, shop: item.shop, url: item.url, qty: 1, unitCents: 5900, currency: 'EUR' }]; return route.fulfill({ json: view() }); });
  const pill = page.locator('.chat-composer .cart-pill'), top = () => page.evaluate(() => Math.round(document.querySelector('#chatColumn .blk').getBoundingClientRect().top));
  for (const after of [0, 14]) {
    lines = [];
    await open(page, card, after);
    if (after) { // the card stands right above the input bar, the reader is further up
      await scrollUp(page, 300);
      await page.evaluate(() => { const feed = document.querySelector('#chatFeed'), gap = document.querySelector('#chatComposer').getBoundingClientRect().top - document.querySelector('#chatColumn .blk').getBoundingClientRect().bottom; feed.dispatchEvent(new WheelEvent('wheel', { bubbles: true })); feed.scrollTop -= gap - 6; });
      await page.waitForTimeout(900); await still(page);
    }
    await expect(pill).toBeHidden();
    const before = await top();
    await page.locator('#chatColumn [data-add="0"]').click();
    await expect(pill).toBeVisible(); await still(page);
    if (after) { expect(Math.abs(await top() - before)).toBeLessThanOrEqual(1); expect(await distance(page)).toBeGreaterThan(200); continue; }
    expect(await distance(page)).toBeLessThan(2);
    const [shown, own] = [await page.locator('#chatColumn .blk').boundingBox(), await pill.boundingBox()];
    expect(own.y - shown.y - shown.height, 'the pill lies on nothing').toBeGreaterThanOrEqual(0);
  }
});

// A quote of a message that is not loaded: the pages back to it are loaded. One the chat no longer has says so and
// leaves the feed following its end.
async function quoting(page, replyTo) {
  await page.request.put('/api/settings', { data: { setupDone: true } });
  const [bot] = await (await page.request.get('/api/bots')).json();
  const now = Date.now();
  const rows = Array.from({ length: 450 }, (_, i) => ({ id: i + 1, botId: bot.id, role: i % 2 ? 'bot' : 'user', text: `Zeile ${i + 1}`, at: now - (450 - i) * 1000, status: 'done' }));
  rows[448] = { ...rows[448], role: 'user', replyTo };
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages`, route => {
    const url = new URL(route.request().url());
    if (route.request().method() !== 'GET') return route.fallback();
    const before = Number(url.searchParams.get('before') || Infinity), limit = Number(url.searchParams.get('limit') || 200);
    return route.fulfill({ json: rows.filter(row => row.id < before).slice(-limit) });
  });
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; setTimeout(() => this.onopen?.()); } close() {} }; });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#chatColumn [data-message-id="450"]')).toBeVisible();
  await page.waitForTimeout(500);
  return { bot, now };
}

test('a quote of a message that is not loaded loads back to it', async ({ page }) => {
  await quoting(page, 5);
  await page.locator('#chatColumn [data-quote="5"]').click();
  await expect(page.locator('#chatColumn [data-message-id="5"]')).toBeInViewport();
});

test('a quote of a message that is gone says so, and the feed keeps following', async ({ page }) => {
  const { bot, now } = await quoting(page, 100000);
  await page.locator('#chatColumn [data-quote="100000"]').click();
  await expect(page.locator('#toast')).toContainText('nicht mehr da');
  await page.evaluate(value => window.__stream.onmessage({ data: JSON.stringify(value) }), { type: 'message', message: { id: 451, botId: bot.id, role: 'bot', text: Array.from({ length: 80 }, (_, i) => `Absatz ${i}`).join('\n\n'), at: now + 1000, status: 'done' } });
  await expect(page.locator('#chatColumn [data-message-id="451"]')).toBeVisible();
  await expect.poll(() => page.locator('#chatFeed').evaluate(feed => feed.scrollHeight - feed.scrollTop - feed.clientHeight)).toBeLessThan(80);
});
