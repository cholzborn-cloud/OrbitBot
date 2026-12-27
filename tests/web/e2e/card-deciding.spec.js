import { expect, test } from '@playwright/test';

// The click on an approval sits at once; the tick only comes with the server's answer.
const base = { kind: 'approval', reason: 'veroeffentlichen', label: 'Veröffentlichen', alwaysAllow: true, status: 'pending', origin: 'user', expiresAt: null, detail: null, why: null, text: 'Die Seite veröffentlichen' };

async function open(page, request, name, card) {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bot = await (await request.post('/api/bots', { data: { name, harness: 'claude' } })).json();
  const message = { id: 910001, botId: bot.id, role: 'bot', text: '', card, error: false, attachments: [], reactions: [], createdAt: Date.now() };
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
  await page.route(new RegExp(`/api/bots/${bot.id}/messages(\\?.*)?$`), route => route.request().method() === 'GET' ? route.fulfill({ json: [message] }) : route.continue());
  await page.goto(`/#bot=${bot.id}`);
  const send = event => page.evaluate(event => window.__stream.onmessage({ data: JSON.stringify(event) }), event);
  return { bot, message, send, box: page.locator('.approval-card[data-message-id="910001"]') };
}
/** Answers to `POST approvals/{id}` wait until the test lets them go. */
async function held(page) {
  const posts = [];
  await page.route('**/api/approvals/*', route => { posts.push(route); });
  return posts;
}
const opacity = locator => locator.evaluate(el => getComputedStyle(el).opacity);

test('an approval shows the choice at once and no tick before the answer', async ({ page, request }) => {
  const { bot, message, send, box } = await open(page, request, 'Tipka', { ...base, approvalId: 501 });
  try {
    const posts = await held(page);
    const allow = box.locator('[data-approval="allow"]'), deny = box.locator('[data-approval="deny"]');
    await allow.click();
    await expect(box).toHaveAttribute('data-deciding', '');
    await expect(allow).toHaveAttribute('data-chosen', '');
    await expect.poll(() => opacity(deny)).toBe('0.35');
    expect(await opacity(allow)).toBe('1');
    // Something else arrives while the answer is on its way: the chat is drawn anew, the choice and the lock stay.
    await send({ type: 'message', message: { ...message, id: 910002, card: null, text: 'Ich warte.' } });
    await expect(page.locator('#chatColumn').getByText('Ich warte.')).toBeVisible();
    await expect(allow).toHaveAttribute('data-chosen', '');
    await expect(allow).toBeDisabled();
    await expect(deny).toBeDisabled();
    await expect(box.locator('.chat-result')).toHaveCount(0);
    await deny.click({ force: true });
    await allow.click({ force: true });
    expect(posts).toHaveLength(1);

    // It fails: both buttons work again, no tick.
    await posts[0].fulfill({ status: 500, json: { error: 'x' } });
    await expect(deny).toBeEnabled();
    await expect(box).not.toHaveAttribute('data-deciding', '');
    await expect.poll(() => opacity(deny)).toBe('1');
    await expect(box.locator('.chat-result')).toHaveCount(0);

    // It succeeds, and the server's new card brings the tick.
    await allow.click();
    await expect.poll(() => posts.length).toBe(2);
    await posts[1].fulfill({ json: {} });
    await expect(box.locator('.chat-result')).toHaveCount(0);
    await send({ type: 'message', message: { ...message, card: { ...message.card, status: 'allowed' } } });
    await expect(box).toHaveClass(/\bis-settling\b/);
    await expect(box.locator('.chat-result svg')).toHaveCount(1);
    expect(await box.locator('.chat-result svg').evaluate(el => getComputedStyle(el).animationName)).toBe('fg-tick');
  } finally { await request.delete(`/api/bots/${bot.id}`); }
});

test('"Immer erlauben" whose second step fails gives the buttons back', async ({ page, request }) => {
  const { bot, box } = await open(page, request, 'Immerka', { ...base, approvalId: 502 });
  try {
    await page.route('**/api/approval-rules', route => route.fulfill({ status: 201, json: {} }));
    await page.route('**/api/approvals/*', route => route.fulfill({ status: 500, json: { error: 'x' } }));
    await box.locator('[data-approval="always"]').click();
    for (const name of ['always', 'deny', 'allow']) await expect(box.locator(`[data-approval="${name}"]`)).toBeEnabled();
    await expect(box).not.toHaveAttribute('data-deciding', '');
    await expect(box.locator('.chat-result')).toHaveCount(0);
  } finally { await request.delete(`/api/bots/${bot.id}`); }
});

test('a card for several actions shows the choice, and shrinks once the server has answered', async ({ page, request }) => {
  const item = (n, text) => ({ n, reason: 'veroeffentlichen', text, detail: null, status: 'pending' });
  const card = { kind: 'batch', approvalId: 503, status: 'pending', origin: 'user', expiresAt: null, items: [item(1, 'Seite eins veröffentlichen'), item(2, 'Seite zwei veröffentlichen')], questions: [] };
  const { bot, message, send, box } = await open(page, request, 'Stapelka', card);
  try {
    const posts = await held(page);
    const allow = box.locator('[data-bc="allow"]'), deny = box.locator('[data-bc="deny"]');
    await deny.click();
    await expect(deny).toHaveAttribute('data-chosen', '');
    await expect.poll(() => opacity(allow)).toBe('0.35');
    expect(await opacity(deny)).toBe('1');
    await posts[0].fulfill({ status: 500, json: { error: 'x' } });
    await expect(allow).toBeEnabled();
    await expect(box).not.toHaveAttribute('data-deciding', '');

    await allow.click();
    await expect.poll(() => posts.length).toBe(2);
    await posts[1].fulfill({ json: {} });
    await expect(box.locator('.batch-card__result')).toHaveCount(0);
    const before = (await box.boundingBox()).height;
    await send({ type: 'message', message: { ...message, card: { ...card, status: 'allowed', items: [{ ...card.items[0], status: 'allowed' }, { ...card.items[1], status: 'denied' }] } } });
    await expect(box).toHaveClass(/\bis-settling\b/);
    await expect(box.locator('.batch-card__result')).toHaveText('1 von 2 erlaubt');
    await expect.poll(async () => (await box.boundingBox()).height).toBeLessThan(before);
  } finally { await request.delete(`/api/bots/${bot.id}`); }
});

test('the open Orbi in the header is glad too, and a stop says so to the sidebar', async ({ page, request }) => {
  const { bot, send } = await open(page, request, 'Kopfka', { ...base, approvalId: 504, status: 'allowed' });
  try {
    const figure = page.locator('#chatAvatarNew .orbi');
    await expect(figure).toBeVisible();
    const state = () => figure.evaluate(el => el._orbi.state);
    await page.evaluate(botId => window.dispatchEvent(new CustomEvent('orbit:orbi-joy', { detail: { botId } })), bot.id);
    expect(await state()).toBe('done');
    await expect.poll(state, { timeout: 4000 }).toBe('normal');
    await page.evaluate(() => { window.__stops = []; window.addEventListener('orbit:run-stopped', event => window.__stops.push(event.detail)); });
    await page.route('**/api/bots/*/stop', route => route.fulfill({ status: 500, json: { error: 'x' } }));
    await send({ type: 'status', botId: bot.id, working: true });
    await page.locator('#chatSend').click();
    await expect.poll(() => page.evaluate(() => window.__stops)).toEqual([{ botId: bot.id, failed: false }, { botId: bot.id, failed: true }]);
  } finally { await request.delete(`/api/bots/${bot.id}`); }
});

test('reduced motion: a decided card and a flipped switch are there at once', async ({ page, request }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const { bot, message, send, box } = await open(page, request, 'Ruhka', { ...base, approvalId: 505 });
  const running = () => page.evaluate(() => document.getAnimations().filter(a => a.playState === 'running' && a.effect.getComputedTiming().duration > 1 && a.effect.getComputedTiming().iterations !== Infinity).length);
  const { notifications, sound } = await (await request.get('/api/settings')).json(); // the flipped switch changes these
  try {
    await page.route('**/api/approvals/*', route => route.fulfill({ json: {} }));
    await box.locator('[data-approval="allow"]').click();
    expect(await running()).toBe(0);
    await send({ type: 'message', message: { ...message, card: { ...message.card, status: 'allowed' } } });
    await expect(box.locator('.chat-result')).toBeVisible();
    expect(await running()).toBe(0);
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: {}, cancelable: true })));
    // Named: the first switch of the page is "Weniger Bewegung", which would stay on for every later spec.
    const flip = page.locator('.switch:has(input[data-toggle="notify"])');
    await expect(flip).toBeVisible();
    await page.waitForTimeout(500);
    const saved = page.waitForResponse(response => response.url().endsWith('/api/settings') && response.request().method() !== 'GET');
    await flip.click();
    expect(await running()).toBe(0);
    await saved;
  } finally {
    await request.put('/api/settings', { data: { notifications, sound } });
    await request.delete(`/api/bots/${bot.id}`);
  }
});
