import { expect, test } from '@playwright/test';
import { orbiCall, readPages, runAsOrbi } from './helpers/orbi.js';

// The cart of an Orbi's chat against the real server: the pill over the input bar, the page that rises from it, the steps on
// the page of a product, and "Zur Kasse", the one thing in it that writes a message.
const item = (n, name, shop, price, more) => ({ name, shop, price, url: `https://shop.example/p/${n}`, note: 'Gut bewertet.', ...more });
const items = [item(1, 'Teekanne aus Glas', 'Haushalt Nord', '24,00 €'), item(2, 'Wollsocken', 'Strickladen', '12,50 €'), item(3, 'Schneidebrett aus Eiche', 'Haushalt Nord', '31,00 €')];
let bot;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  [bot] = await (await request.get('/api/bots')).json();
  const card = { type: 'products', items };
  expect(await runAsOrbi(request, [readPages(card), orbiCall('show', { card, text: 'Drei Vorschläge.' }), 'echo END'].join('\n'))).toMatch(/"shown":true.* HTTP=200/);
});
test.beforeEach(async ({ request, page }) => {
  await request.delete(`/api/bots/${bot.id}/cart`);
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('.blk--products').last()).toBeVisible();
});
test.afterAll(async ({ request }) => { await request.delete(`/api/bots/${bot.id}/cart`); });

const inCart = async request => (await (await request.get(`/api/bots/${bot.id}/cart`)).json()).items;
const said = async request => (await (await request.get(`/api/bots/${bot.id}/messages`)).json()).filter(m => m.role === 'user' && /Bestellung aus meinem Warenkorb/.test(m.text)).length;
const product = page => page.locator('.blk--products').last();
const pill = page => page.locator('.chat-composer .cart-pill');
const cart = page => page.locator('.modal.open .cart-page');
const row = (page, name) => cart(page).locator('.cart-row:not(.is-gone)', { hasText: name });
const put = async (page, ...numbers) => { for (const n of numbers) { await product(page).locator(`[data-add="${n}"]`).click(); await expect(product(page).locator(`[data-add="${n}"]`)).toHaveClass(/is-in/); } };

test('the pill comes with the first item and goes with the last; it lies on no message', async ({ page, request }) => {
  await expect(pill(page)).toBeHidden();
  await put(page, 0);
  await expect(pill(page)).toBeVisible(); await expect(pill(page)).toHaveText('1');
  await put(page, 1, 2);
  await expect(pill(page)).toHaveText('3');
  await expect.poll(async () => (await inCart(request)).length).toBe(3);
  await expect.poll(() => page.evaluate(() => {
    const last = document.querySelector('#chatColumn').lastElementChild.getBoundingClientRect().bottom, own = document.querySelector('.chat-composer .cart-pill').getBoundingClientRect();
    return own.top - last;
  })).toBeGreaterThanOrEqual(0);
  const right = async target => { const box = await target.boundingBox(); return box.x + box.width; };
  await expect.poll(async () => Math.abs(await right(pill(page)) - await right(page.locator('.chat-composer-inner')))).toBeLessThan(1);
  await request.delete(`/api/bots/${bot.id}/cart`); // the Orbi empties it
  await expect(pill(page)).toBeHidden();
});

test('the cart takes the place of the chat: a card per shop, quantities at once, and it stays open when it is empty', async ({ page, request }) => {
  await put(page, 0, 1, 2);
  await pill(page).click();
  const side = await page.locator('#sidebar').boundingBox();
  await expect(cart(page).locator('.cart-shop')).toHaveCount(2);
  await expect.poll(async () => (await cart(page).boundingBox()).y).toBe(0);
  expect((await cart(page).boundingBox()).x).toBeGreaterThanOrEqual(side.x + side.width);
  await expect(cart(page).locator('.cart-shop', { hasText: 'Haushalt Nord' }).locator('.cart-shop__sum')).toHaveText('55,00 €');
  await expect(cart(page).locator('.cart-bar__sum')).toHaveText('67,50 € · ohne Versand');
  await row(page, 'Wollsocken').getByRole('button', { name: 'Mehr' }).click();
  await expect(cart(page).locator('[data-total]')).toHaveText('80,00 €');
  await expect.poll(async () => (await inCart(request)).find(i => i.name === 'Wollsocken').qty).toBe(2);
  // The Orbi changes it meanwhile.
  const tea = (await inCart(request)).find(i => i.name.startsWith('Teekanne'));
  await request.patch(`/api/bots/${bot.id}/cart/${tea.id}`, { data: { qty: 0 } });
  await expect(cart(page).locator('.cart-row')).toHaveCount(2);
  await expect(cart(page).locator('[data-total]')).toHaveText('56,00 €');
  await page.waitForTimeout(500); // a bin that just moved takes no tap for a moment (CALM in cart.js)
  await row(page, 'Schneidebrett').getByRole('button', { name: /Entfernen/ }).dblclick(); // one, not also the next
  await expect(cart(page).locator('.cart-row')).toHaveCount(1);
  await expect(row(page, 'Wollsocken').locator('output')).toHaveText('2');
  await page.waitForTimeout(600); // after a row left, no tap counts for that long (restless in cart-window.js)
  await row(page, 'Wollsocken').getByRole('button', { name: 'Weniger' }).click();
  await row(page, 'Wollsocken').getByRole('button', { name: /Entfernen/ }).click({ delay: 500 });
  await expect(cart(page).locator('.cart-empty')).toBeVisible();
  await expect(cart(page).locator('.cart-foot')).toBeHidden();
  await expect(cart(page).getByRole('button', { name: 'Menü für den Warenkorb' })).toBeHidden();
  await expect.poll(async () => (await inCart(request)).length).toBe(0);
  await expect(cart(page)).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(cart(page)).toHaveCount(0);
  await expect(page.locator('#chatInput')).toBeFocused(); // the pill it came from is gone
});

test('the page of a product: the button becomes the steps, the cart opens over it and leads back', async ({ page, request }) => {
  const sheet = page.locator('.modal.open .pw'), own = sheet.locator('.cart-pill');
  await product(page).locator('[data-open="1"]').click();
  await expect(own).toBeHidden();
  // Tab goes past the steps that lie hidden behind "In den Warenkorb".
  await sheet.locator('[data-act="cart"]').focus();
  await page.keyboard.press('Tab');
  await expect(sheet.locator('[data-act="buy"]')).toBeFocused();
  await sheet.getByRole('button', { name: 'In den Warenkorb' }).dblclick(); // the second one neither takes it out nor adds one
  await expect(own).toHaveText('1');
  await expect(sheet.locator('.cart-steps output')).toHaveText('1');
  await expect(page.locator('.prod-air')).toHaveCount(0); // the picture has landed
  await sheet.getByRole('button', { name: 'Mehr' }).click();
  await expect(own).toHaveText('2');
  await expect.poll(async () => (await inCart(request))[0]?.qty).toBe(2);
  await own.click();
  await expect(row(page, 'Wollsocken')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(cart(page)).toHaveCount(0);
  await expect(sheet.locator('.pw-name')).toHaveText('Wollsocken');
  await expect(own).toBeFocused();
  // In the cart now: from the top Tab gets past the button that lies hidden behind the steps.
  const reach = async target => { for (let n = 0; n < 12 && !await target.evaluate(element => element === document.activeElement); n++) await page.keyboard.press('Tab'); await expect(target).toBeFocused(); };
  await reach(sheet.getByRole('button', { name: 'Mehr', exact: true }));
  await reach(sheet.locator('[data-act="buy"]'));
  await sheet.getByRole('button', { name: 'Weniger' }).click();
  await sheet.getByRole('button', { name: /Entfernen/ }).click({ delay: 500 });
  await expect(sheet.getByRole('button', { name: 'In den Warenkorb' })).toBeVisible();
  await expect(own).toBeHidden();
  await expect.poll(async () => (await inCart(request)).length).toBe(0);
});

test('a change that fails goes back and says so', async ({ page }) => {
  await put(page, 0);
  await pill(page).click();
  await page.route('**/api/bots/*/cart/*', route => route.request().method() === 'PATCH' ? route.fulfill({ status: 500, json: { error: 'Geht gerade nicht.' } }) : route.continue());
  await row(page, 'Teekanne').getByRole('button', { name: 'Mehr' }).click();
  const note = page.getByText('Geht gerade nicht.').first();
  await expect(note).toBeVisible();
  await expect(row(page, 'Teekanne').locator('output')).toHaveText('1');
  await expect(cart(page).locator('[data-total]')).toHaveText('24,00 €');
});

// The answer to the user's own change can reach the app after the news of a later one (a slow server or a busy computer).
test('a late answer to a tap does not bring back what was taken out meanwhile', async ({ page, request }) => {
  await put(page, 0, 1);
  await pill(page).click();
  await expect(cart(page).locator('.cart-row')).toHaveCount(2);
  let release, held;
  const gate = new Promise(resolve => { release = resolve; });
  const answered = new Promise(resolve => { held = resolve; });
  await page.route('**/api/bots/*/cart/*', async route => {
    const response = await route.fetch(); // the server has done it, the app has not heard yet
    held(); await gate;
    await route.fulfill({ response });
  });
  await row(page, 'Wollsocken').getByRole('button', { name: 'Mehr' }).click();
  await answered;
  const tea = (await inCart(request)).find(i => i.name.startsWith('Teekanne'));
  await request.patch(`/api/bots/${bot.id}/cart/${tea.id}`, { data: { qty: 0 } }); // the Orbi changes it
  await expect(row(page, 'Teekanne')).toHaveCount(0);
  const late = page.waitForResponse(response => response.request().method() === 'PATCH');
  release(); await (await late).finished();
  await page.evaluate(() => new Promise(resolve => setTimeout(resolve, 100))); // the app has read it
  await expect(row(page, 'Teekanne')).toHaveCount(0);
  await expect(row(page, 'Wollsocken').locator('output')).toHaveText('2');
  await expect(cart(page).locator('[data-total]')).toHaveText('25,00 €');
});

test('"Warenkorb leeren" asks first; another chat in the sidebar closes the cart', async ({ page, request }) => {
  await put(page, 0, 1);
  await pill(page).click();
  const menu = cart(page).getByRole('button', { name: 'Menü für den Warenkorb' });
  await menu.click();
  await page.getByRole('menuitem', { name: 'Warenkorb leeren' }).click();
  await page.locator('.modal.open .dialog-footer [data-close]').click();
  await expect(cart(page).locator('.cart-row')).toHaveCount(2);
  await expect(page.getByRole('menuitem')).toHaveCount(0); await expect(page.locator('[data-yes]')).toHaveCount(0);
  await menu.click();
  await page.getByRole('menuitem', { name: 'Warenkorb leeren' }).click();
  await page.locator('.modal.open [data-yes]').click();
  await expect(cart(page).locator('.cart-empty')).toBeVisible();
  await expect.poll(async () => (await inCart(request)).length).toBe(0);
  await page.locator('#sbPins, #sbList').getByText(bot.name, { exact: true }).first().click();
  await expect(cart(page)).toHaveCount(0);
});

test('with less motion nothing flies', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.evaluate(() => { window.__flew = 0; new MutationObserver(all => { for (const { addedNodes } of all) for (const node of addedNodes) if (node.classList?.contains('prod-air')) window.__flew++; }).observe(document.body, { childList: true }); });
  await put(page, 0);
  await expect(pill(page)).toHaveText('1');
  expect(await page.evaluate(() => window.__flew)).toBe(0);
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await put(page, 1);
  expect(await page.evaluate(() => window.__flew)).toBe(1);
});

test('"Zur Kasse" writes exactly one message, also with a double click, and leads to the chat', async ({ page, request }) => {
  const before = await said(request);
  await put(page, 0);
  await product(page).locator('[data-open="1"]').click();
  await page.locator('.pw .cart-pill').click();
  await expect.poll(async () => (await cart(page).boundingBox()).y).toBe(0);
  await cart(page).getByRole('button', { name: 'Zur Kasse' }).dblclick();
  await expect(page.locator('.modal.open')).toHaveCount(0);
  await expect.poll(() => said(request)).toBe(before + 1);
  await page.waitForTimeout(600);
  expect(await said(request)).toBe(before + 1);
});
