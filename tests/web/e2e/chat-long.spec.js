import { expect, test } from '@playwright/test';

// A chat that stays open for days: a change draws only the rows it changes, and the chat keeps a limited number of
// messages. Counted in rows, not in time. Messages are mocked, the live stream is pushed into.

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  for (const name of ['Orbi', 'Bea']) if (!bots.some(bot => bot.name === name)) await request.post('/api/bots', { data: { name } });
});

const PAGE = 200, SHOWN_MAX = 300; // chat.js
const start = Date.now() - 20 * 3600000;

/** Opens a chat with the messages 1 … count; the server hands out pages like the real one. */
async function open(page, count, change = message => message, last = `.chat-entry[data-message-id="${count}"]`) {
  const bots = await (await page.request.get('/api/bots')).json();
  const me = bots.find(bot => bot.name === 'Orbi'), bea = bots.find(bot => bot.name === 'Bea');
  const row = id => change({ id, botId: me.id, role: id % 4 === 1 ? 'user' : 'bot', text: id % 5 ? `Nachricht ${id}.` : `Nachricht ${id}.\n\n- eins\n- zwei`, at: start + id * 60000, status: 'done', ...(id % 4 === 1 ? {} : { msgKind: 'final' }) });
  const server = Array.from({ length: count }, (_, i) => row(i + 1));
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
  await page.route(url => url.pathname === `/api/bots/${me.id}/messages`, route => {
    if (route.request().method() !== 'GET') return route.continue();
    const query = new URL(route.request().url()).searchParams, before = Number(query.get('before')) || Infinity;
    return route.fulfill({ json: server.filter(message => message.id < before).slice(-(Number(query.get('limit')) || PAGE)) });
  });
  await page.goto('/');
  await expect(page.locator(last)).toBeVisible();
  const emit = event => page.evaluate(event => window.__stream.onmessage({ data: JSON.stringify(event), lastEventId: '' }), event);
  const push = message => { const at = server.findIndex(old => old.id === message.id); if (at < 0) server.push(message); else server[at] = message; return emit({ type: 'message', message, bot: { id: me.id, working: false } }); };
  return { me, bea, row, emit, push };
}
const entry = (page, id) => page.locator(`.chat-entry[data-message-id="${id}"]`);
const shown = page => page.locator('#chatColumn .chat-entry').evaluateAll(list => list.map(el => Number(el.dataset.messageId)));
/** Which messages are built anew while `act` runs. */
async function rebuilt(page, act) {
  await page.waitForTimeout(400);
  await page.evaluate(() => {
    window.__rows = [];
    window.__watch = new MutationObserver(list => { for (const { addedNodes } of list) for (const node of addedNodes) if (node.nodeType === 1) for (const el of [node, ...node.querySelectorAll('[data-message-id]')]) if (el.dataset.messageId) window.__rows.push(Number(el.dataset.messageId)); });
    window.__watch.observe(document.querySelector('#chatColumn'), { childList: true, subtree: true });
  });
  await act();
  await page.waitForTimeout(400);
  return page.evaluate(() => { window.__watch.disconnect(); return window.__rows; });
}
/** Many messages at once: without motion they do not wait for each other's entry (chat.js STAGGER_MS). */
async function pushMany(page, push, row, from, to) {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  for (let id = from; id <= to; id++) await push(row(id));
}
const atEnd = page => page.locator('#chatFeed').evaluate(el => el.scrollHeight - el.clientHeight - el.scrollTop);

test('a change draws only the rows it changes', async ({ page }) => {
  const { me, bea, row, emit, push } = await open(page, 120);
  expect(await rebuilt(page, () => push(row(121)))).toEqual([121]);
  expect(await rebuilt(page, () => push(row(122)))).toEqual([122]);
  expect(await rebuilt(page, () => push({ ...row(60), text: 'Geändert.' }))).toEqual([60]);
  await expect(entry(page, 60)).toContainText('Geändert.');
  expect(await rebuilt(page, () => emit({ type: 'status', botId: me.id, working: true, status: 'Liest' }))).toEqual([]);
  expect(await rebuilt(page, () => emit({ type: 'status', botId: me.id, working: false, status: '' }))).toEqual([]);
  expect(await rebuilt(page, () => emit({ type: 'bot', bot: { ...bea, name: 'Beate' } }))).toEqual([]);
  expect((await shown(page)).length).toBe(122);
});

// The map service was gone: every card with a map was built anew with every message, forever, and asked again each time.
test('a picture that keeps failing does not have its row built anew with every message', async ({ page }) => {
  const file = { id: 'bild-weg', name: 'bild.png', mediaType: 'image/png', size: 900 };
  let asked = 0, gone = true;
  await page.route(/\/api\/attachments\/bild-weg/, route => {
    if (route.request().resourceType() === 'image') asked++; // not the page's own question whether the file is there
    return gone ? route.abort() : route.fulfill({ contentType: 'image/svg+xml', body: '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"/>' });
  });
  const { row, push } = await open(page, 40, message => (message.id === 38 ? { ...message, role: 'bot', attachments: [file] } : message));
  await expect(entry(page, 38).locator('.chat-missing')).toBeVisible();
  const anew = [];
  for (let id = 41; id <= 52; id++) anew.push(...await rebuilt(page, () => push(row(id))));
  const times = anew.filter(id => id === 38).length;
  expect(times).toBeGreaterThan(0); // asked for again with the next draws …
  expect(times).toBeLessThan(7); // … and then less and less often, not with all twelve
  expect(asked).toBeLessThan(9);
  await expect(entry(page, 38).locator('.chat-missing')).toBeVisible();
  gone = false; // back online, it is there with the next draw
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:resync')));
  await push(row(53));
  await expect(entry(page, 38).locator('.chat-missing')).toHaveCount(0);
});

test('a picture that failed comes back by itself, without a new message', async ({ page }) => {
  const file = { id: 'bild-spaeter', name: 'bild.png', mediaType: 'image/png', size: 900 };
  let asked = 0, gone = true;
  await page.route(/\/api\/attachments\/bild-spaeter/, route => {
    if (route.request().resourceType() === 'image') asked++; // not the page's own question whether the file is there
    return gone ? route.abort() : route.fulfill({ contentType: 'image/svg+xml', body: '<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"/>' });
  });
  const { row, push } = await open(page, 40, message => (message.id === 38 ? { ...message, role: 'bot', attachments: [file] } : message));
  for (let id = 41; asked < 3; id++) { await push(row(id)); await page.waitForTimeout(300); }
  await expect(entry(page, 38).locator('.chat-missing')).toBeVisible();
  gone = false;
  await expect(entry(page, 38).locator('.chat-missing')).toHaveCount(0, { timeout: 10000 });
});

test('marked text, the focus and what is typed stay when a message comes in', async ({ page }) => {
  const { row, push } = await open(page, 40, message => (message.id === 38 ? { ...message, role: 'bot', card: { kind: 'question', question: 'Welche Farbe?', options: ['Rot', 'Blau'], multi: false } } : message));
  const field = page.locator('#chatColumn [data-keep]').first();
  await field.fill('Grün');
  await field.evaluate(el => el.setSelectionRange(2, 3));
  await push(row(42)); // of the Orbi: a message of the user would close the question
  await expect(entry(page, 42)).toBeVisible();
  await expect(field).toBeFocused();
  expect(await field.evaluate(el => [el.value, el.selectionStart, el.selectionEnd])).toEqual(['Grün', 2, 3]);
  await entry(page, 40).locator('.chat-bubble').evaluate(el => getSelection().selectAllChildren(el));
  await push(row(43));
  await expect(entry(page, 43)).toBeVisible();
  expect(await page.evaluate(() => getSelection().toString())).toContain('Nachricht 40.');
});

test('an open chat keeps a limited number of messages, the older ones load again without a hole', async ({ page }) => {
  const { row, push } = await open(page, 250, message => (message.id === 340 ? { ...message, replyTo: 100 } : message));
  await pushMany(page, push, row, 251, 352);
  await expect(entry(page, 352)).toBeVisible();
  const kept = await shown(page);
  expect(kept.length).toBeLessThanOrEqual(SHOWN_MAX);
  expect(kept.at(-1)).toBe(352);
  expect(kept).toEqual(Array.from({ length: kept.length }, (_, i) => kept[0] + i));
  await expect.poll(() => atEnd(page)).toBeLessThan(2);
  // An answer still says what it answers, also when that message went.
  await expect(entry(page, 340).locator('.chat-quote')).toContainText('Nachricht 100.');
  await page.locator('[data-load-more]').evaluate(el => el.click());
  await expect.poll(async () => (await shown(page))[0]).toBe(Math.max(1, kept[0] - PAGE));
  const all = await shown(page);
  expect(all).toEqual(Array.from({ length: all.length }, (_, i) => all[0] + i));
});

test('whoever reads further up, or has marked text, loses no message', async ({ page }) => {
  const { row, push } = await open(page, 200, message => ({ ...message, role: 'bot' })); // a message of the user goes to the end by itself
  const feed = page.locator('#chatFeed');
  await feed.hover();
  await page.mouse.wheel(0, -3000);
  await expect.poll(() => atEnd(page)).toBeGreaterThan(1000);
  await page.waitForTimeout(300);
  const spot = () => page.evaluate(() => { const top = document.querySelector('#chatFeed').getBoundingClientRect().top + 120; const el = [...document.querySelectorAll('#chatColumn .chat-entry')].find(el => el.getBoundingClientRect().bottom > top); return [el.dataset.messageId, Math.round(el.getBoundingClientRect().top)]; });
  const before = await spot();
  await pushMany(page, push, row, 201, 310);
  await expect(entry(page, 310)).toBeAttached();
  const after = await spot();
  expect(after[0]).toBe(before[0]);
  expect(Math.abs(after[1] - before[1])).toBeLessThanOrEqual(1);
  expect((await shown(page)).length).toBe(310);
  // Back at the end, the marked text keeps the chat as it is; without it the next message trims it.
  await page.mouse.wheel(0, 60000);
  await expect.poll(() => atEnd(page)).toBeLessThan(2);
  await page.waitForTimeout(400);
  await entry(page, 310).locator('.chat-bubble').evaluate(el => getSelection().selectAllChildren(el));
  await push(row(311));
  await expect(entry(page, 311)).toBeVisible();
  expect((await shown(page)).length).toBe(311);
  await page.evaluate(() => getSelection().removeAllRanges());
  await push(row(312));
  await expect.poll(async () => (await shown(page)).length).toBe(PAGE);
});

test('a quote whose message went leads back to it', async ({ page }) => {
  const { row, push } = await open(page, 200, message => (message.id === 312 ? { ...message, replyTo: 30 } : message));
  await pushMany(page, push, row, 201, 312);
  await expect.poll(async () => (await shown(page)).length).toBeLessThanOrEqual(SHOWN_MAX);
  await expect(entry(page, 30)).toHaveCount(0);
  await entry(page, 312).locator('.chat-quote').click();
  await expect(entry(page, 30)).toBeInViewport();
  // It stays there, also when something new comes in at the end.
  await page.waitForTimeout(900);
  await push(row(314));
  await page.waitForTimeout(400);
  await expect(entry(page, 30)).toBeInViewport();
});

test('an open menu goes along when its card stays and a new message moves the chat', async ({ page }) => {
  const { row, push } = await open(page, 40, message => (message.id === 40 ? { ...message, role: 'bot', text: '', card: { kind: 'draft', status: 'draft', channel: 'email', recipients: ['anna@example.org'], cc: [], subject: 'Hallo', body: 'Hallo Anna,\n\nbis morgen.' } } : message), '.chat-card.draft');
  const arrow = page.locator('[data-draft-menu]'), menu = page.getByRole('menu');
  await arrow.evaluate(el => { window.arrow = el; });
  await arrow.click();
  await expect(menu).toBeVisible();
  const gap = async () => { const [a, m] = [await arrow.boundingBox(), await menu.boundingBox()]; return Math.round(m.y > a.y ? m.y - a.y - a.height : a.y - m.y - m.height); };
  await page.waitForTimeout(400);
  const before = await gap(), at = (await arrow.boundingBox()).y;
  await push(row(42));
  await push(row(43));
  await expect(entry(page, 43)).toBeVisible();
  await expect.poll(async () => (await arrow.boundingBox()).y).toBeLessThan(at - 40);
  await expect.poll(gap).toBe(before);
  await expect(menu).toBeVisible();
  expect(await page.evaluate(() => window.arrow.isConnected)).toBe(true);
});
