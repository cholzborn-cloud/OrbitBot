import { expect, test } from '@playwright/test';
import { orbiCall, readPages, runAsOrbi } from './helpers/orbi.js';
import { shot } from './helpers/shots.js';
import { ADDRESS, allowAndHandoff, askToBuy, both, claimOrder, clickFertig, ensureEntry, idle, lastBlock, openChat, orderBody, orderStatus, payWithCard, SCREEN_CHECKOUT, SHOP, useBot } from './helpers/step7.js';

// A paid order takes what was bought out of the cart, and every part of the open app says so at once. The purchase runs
// on the loopback fake shop with the published test card only.
test.skip(!SHOP, 'SHOP_ORIGIN (the fake shop) is not set');
test.describe.configure({ mode: 'serial' });

const item = (n, name, shop, price) => ({ name, shop, price, url: `https://shop.example/p/${n}`, note: 'Gut bewertet.' });
const items = [item(1, 'Kaffeebohnen 1 kg', 'Kaffeeshop', '12,90 €'), item(2, 'Wollsocken', 'Strickladen', '12,50 €')];
let bot;

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  bot = await useBot(request);
  await request.post(`/api/bots/${bot.id}/pause`, { data: { paused: false } });
  await ensureEntry(request, ADDRESS);
});
test.afterAll(async ({ request }) => {
  await request.delete(`/api/bots/${bot.id}/cart`);
  // The pay card kept the test card; the specs after this one make their own, by name.
  for (const entry of (await (await request.get('/api/secrets')).json()).filter(e => e.kind === 'payment_card')) await request.delete(`/api/secrets/${entry.id}`);
});

const product = page => page.locator('.blk--products').last();
const pill = page => page.locator('.chat-composer .cart-pill');
const cart = page => page.locator('.modal.open .cart-page');
const inCart = async request => (await (await request.get(`/api/bots/${bot.id}/cart`)).json()).items.map(i => i.name);
const cartLines = async request => (await (await request.get(`/api/bots/${bot.id}/messages`)).json()).filter(m => m.card?.icon === 'cart' && m.card.title === 'Warenkorb').length;

/** A fresh cart filled by the user's taps on the products `numbers`, with the cart card in the chat. */
async function fill(page, request, numbers) {
  await idle(request);
  await request.delete(`/api/bots/${bot.id}/cart`);
  const card = { type: 'products', items };
  expect(await runAsOrbi(request, [readPages(card), orbiCall('show', { card, text: 'Zwei Vorschläge.' }), 'echo END'].join('\n'))).toMatch(/"shown":true.* HTTP=200/);
  await openChat(page);
  for (const n of numbers) { await product(page).locator(`[data-add="${n}"]`).click(); await expect(product(page).locator(`[data-add="${n}"]`)).toHaveClass(/is-in/); }
  await expect(pill(page)).toHaveText(String(numbers.length));
  await idle(request);
  expect(await runAsOrbi(request, [orbiCall('cart/show', {}), 'echo END'].join('\n'))).toMatch(/HTTP=200/);
  await expect(page.locator('.blk--cart').last()).toContainText('Kaffeebohnen');
}

test('paying on the pay card takes the bought item out of the cart and leaves the other shop', async ({ page, request }) => {
  test.setTimeout(120000);
  await fill(page, request, [0, 1]);
  await idle(request);
  const order = await askToBuy(page, request, `cart-paid-${Date.now()}`);
  const lines = await cartLines(request);
  await payWithCard(page, '4242 4242 4242 4242');
  await expect.poll(() => orderStatus(request, order.id), { timeout: 30000 }).toBe('paid');
  await expect.poll(() => inCart(request)).toEqual(['Wollsocken']);
  await expect(pill(page)).toHaveText('1');
  await expect(page.locator('.blk--cart').last()).not.toContainText('Kaffeebohnen');
  await expect(page.locator('.blk--cart').last()).toContainText('Wollsocken');
  await expect(product(page).locator('[data-add="0"]')).not.toHaveClass(/is-in/);
  await expect(product(page).locator('[data-add="1"]')).toHaveClass(/is-in/);
  expect(await cartLines(request)).toBe(lines); // no line of its own about the cart
  await pill(page).click();
  await expect(cart(page).locator('.cart-row')).toHaveCount(1);
  await expect(cart(page).locator('.cart-row')).toContainText('Wollsocken');
  await shot(page, 'korb-nach-bestellung-rest');
});

test('the open cart empties while the order is paid', async ({ page, request }) => {
  test.setTimeout(120000);
  await fill(page, request, [0]);
  await idle(request);
  const order = await askToBuy(page, request, `cart-paid-open-${Date.now()}`, orderBody(`cart-paid-open-${Date.now()}`));
  await pill(page).click();
  await expect(cart(page).locator('.cart-row')).toHaveCount(1);
  // The same submit the pay card sends, while the cart lies over the chat.
  expect((await request.post(`/api/orders/${order.id}/pay`, { data: { totalCents: 1290, card: { number: '4242424242424242', expiry: '12/99', cvc: '123', holder: 'Test User' } } })).ok()).toBeTruthy();
  await expect.poll(() => orderStatus(request, order.id), { timeout: 30000 }).toBe('paid');
  await expect(cart(page).locator('.cart-empty')).toBeVisible();
  await expect(cart(page).locator('.cart-row:not(.is-gone)')).toHaveCount(0);
  await shot(page, 'korb-nach-bestellung-leer');
  await page.keyboard.press('Escape');
  await expect(pill(page)).toBeHidden();
  await expect(product(page).locator('[data-add="0"]')).not.toHaveClass(/is-in/);
  await expect(page.locator('#chatFeed')).toContainText('Der Warenkorb ist leer.');
});

// An order nobody could settle: here the Orbi reads another total than the approved one. Only the user can call it paid.
test('"Ja, wurde bezahlt" settles an unclear order by keyboard, pays nothing and empties the cart', async ({ page, request }) => {
  test.setTimeout(120000);
  await fill(page, request, [0]);
  await idle(request);
  const key = `cart-unclear-${Date.now()}`;
  const order = await askToBuy(page, request, key, orderBody(key, { checkoutUrl: SCREEN_CHECKOUT() }));
  await clickFertig(request, order, await allowAndHandoff(page, request, order));
  expect(await claimOrder(request, order.id, { status: 'paid', totalCents: 99 })).toContain('price_mismatch');
  await idle(request);

  const block = lastBlock(page, 'order'), button = block.getByRole('button', { name: 'Ja, wurde bezahlt' });
  await expect(button).toBeVisible();
  await expect(block).toContainText('freigegeben: 12,90 €');
  await expect(block).toContainText('Der Knopf bezahlt nichts');
  await expect(block).not.toContainText('0,99');
  expect(await inCart(request)).toEqual(['Kaffeebohnen 1 kg']);
  await both(page, 'bestellung-unklar', block);
  // The Orbi cannot say it, not even with a card to ask for.
  expect(await runAsOrbi(request, [orbiCall(`app/orders/${order.id}/confirm-paid`, {}), 'echo END'].join('\n'))).toMatch(/app_forbidden.* HTTP=403/);
  expect(await orderStatus(request, order.id)).toBe('unknown');

  await page.setViewportSize({ width: 375, height: 800 });
  await button.scrollIntoViewIfNeeded();
  const box = await button.boundingBox();
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(375);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(375);
  await both(page, 'bestellung-unklar-schmal', block);

  const other = await page.context().newPage();
  await openChat(other);
  await expect(lastBlock(other, 'order').getByRole('button', { name: 'Ja, wurde bezahlt' })).toBeVisible();
  const shopOrders = async () => (await (await request.get(`${SHOP}/__orders`)).json()).orders.length;
  const before = await shopOrders();
  await button.focus();
  await page.keyboard.press('Enter');
  await expect.poll(() => orderStatus(request, order.id)).toBe('paid');
  await expect(block).toContainText('Bestellt, wird verpackt');
  await expect(button).toHaveCount(0);
  await expect(lastBlock(other, 'order').getByRole('button', { name: 'Ja, wurde bezahlt' })).toHaveCount(0);
  await expect.poll(() => inCart(request)).toEqual([]);
  await expect(pill(page)).toBeHidden();
  expect((await request.post(`/api/orders/${order.id}/confirm-paid`, { data: {} })).status()).toBe(409);
  expect(await shopOrders()).toBe(before);
  expect((await (await request.get(`/api/bots/${bot.id}/orders`)).json())[0].id).toBe(order.id);
  await both(page, 'bestellung-geklaert', block);
  await other.close();
});
