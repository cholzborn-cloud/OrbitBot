import { expect, test } from '@playwright/test';
import { orbiCall, runAsOrbi } from './helpers/orbi.js';
import { applyTheme, shot } from './helpers/shots.js';
import { ADDRESS, SCREEN_CHECKOUT, SHOP, claimOrder, createOrder, ctx, ensureEntry, lastOrder, orderBody, orderStatus, payCard, payInShop, payWithCard, useBot } from './helpers/step7.js';

// A real user pays in the fake shop (step 7, ADR 29/30): every decision is a CLICK on a card in the chat, the way a
// person does it (the other shop tests decide through the API). The Orbi is the scripted fake `claude`. The money only
// moves after the user typed a PUBLISHED TEST CARD into the pay card (ADR 31; 4242 4242 4242 4242 is accepted,
// 4000 0000 0000 0002 is declined); the server pays the loopback fake shop. A checkout the server cannot fill falls
// back to the live screen, where the user pays and says "Fertig". No real card, no real shop.
// Needs the fake shop on SHOP_ORIGIN and orbitbotd with SHOP_TEST_ORIGIN=<same> and SHOP_ORDER_EXPIRES_SECONDS=20.
test.skip(!SHOP, 'SHOP_ORIGIN (the fake shop) is not set');
test.describe.configure({ mode: 'serial' });

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  await useBot(request);
  await request.post(`/api/bots/${ctx.bot.id}/pause`, { data: { paused: false } });
  await ensureEntry(request, ADDRESS); // the order path needs an address in the vault; a fresh data folder has none
});
test.beforeEach(async ({ request }) => {
  // Refused (409) while the Orbi still works on the test before: its cards would then stand in this one.
  await expect.poll(async () => (await request.delete(`/api/bots/${ctx.bot.id}/messages`)).status()).toBe(200);
  await request.post(`${SHOP}/__reset`).catch(() => {});
});
test.afterAll(async ({ request }) => { await request.put('/api/settings', { data: { theme: 'system' } }); });
async function begin(page, request, testInfo) {
  const theme = await applyTheme(request, page, testInfo);
  await page.goto(`/#bot=${ctx.bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  return theme;
}
async function orderUpToPayCard(page, request, key, over = {}) {
  expect(await createOrder(request, orderBody(key, over))).toContain('"status":"pending"');
  const order = await lastOrder(request);
  await expect(payCard(page)).toBeVisible();
  await expect(payCard(page)).toContainText('12,90');
  await expect(payCard(page).getByRole('button', { name: 'Immer erlauben' })).toHaveCount(0); // money is never waived
  return order;
}
/** Path A: a checkout the server cannot fill. The pay card hands the live screen to the user. */
async function payUpToHandoff(page, request, key) {
  const order = await orderUpToPayCard(page, request, key, { checkoutUrl: SCREEN_CHECKOUT() });
  await payWithCard(page, '4242 4242 4242 4242');
  await expect.poll(() => orderStatus(request, order.id)).toBe('paying');
  const handoff = page.locator('.chat-handoff').last();
  await expect(handoff).toBeVisible();
  return { order, handoff };
}
const cancel = async (request, order) => {
  expect((await request.post(`/api/orders/${order.id}/cancel`)).ok()).toBeTruthy();
  await expect.poll(() => orderStatus(request, order.id)).toBe('cancelled');
};

test('bezahlen: Testkarte 4242 in der Bezahlkarte, der Server zahlt einmal, Bestellt @step7', async ({ page, request }, testInfo) => {
  test.setTimeout(120000);
  const theme = await begin(page, request, testInfo);
  const order = await orderUpToPayCard(page, request, `live-ok-${theme}-${Date.now()}`);
  await shot(page, 'live-bezahlen-freigabe');
  await payWithCard(page, '4242 4242 4242 4242');
  await expect.poll(() => orderStatus(request, order.id), { timeout: 30000 }).toBe('paid');
  const number = (await (await request.get(`/api/orders/${order.id}`)).json()).orderNo;
  await expect(page.locator('.chat-pay[data-status="paid"]').last()).toContainText('4242');
  await expect(page.locator('.blk--order').last()).toContainText(number);
  await shot(page, 'live-bezahlen-bestellt');
});

test('bezahlen: Testkarte 4000 0000 0000 0002 wird abgelehnt, nichts gilt als bezahlt @step7', async ({ page, request }, testInfo) => {
  test.setTimeout(120000);
  const theme = await begin(page, request, testInfo);
  const order = await orderUpToPayCard(page, request, `live-decl-${theme}-${Date.now()}`);
  await payWithCard(page, '4000 0000 0000 0002');
  await expect.poll(() => orderStatus(request, order.id), { timeout: 30000 }).toBe('declined');
  await expect(page.locator('.chat-pay[data-status="declined"]').last()).toContainText('abgelehnt');
  // Never retried by itself: a new pay card waits for the user.
  await expect(payCard(page)).toBeVisible();
  await expect(page.locator('.blk--order').last()).not.toContainText('Bestellt');
  await shot(page, 'live-bezahlen-abgelehnt');
  await cancel(request, await lastOrder(request));
});

test('bezahlen: eine Kasse, die der Server nicht ausfüllen kann, geht auf den Bildschirm; Fertig, Bestellt @step7', async ({ page, request }, testInfo) => {
  test.setTimeout(120000);
  const theme = await begin(page, request, testInfo);
  const { order, handoff } = await payUpToHandoff(page, request, `live-screen-${theme}-${Date.now()}`);
  await expect(page.locator('.chat-pay[data-status="screen"]').last()).toBeVisible();
  await shot(page, 'live-bezahlen-uebergabe');
  const shopPage = await payInShop(page, '4242 4242 4242 4242');
  await expect(shopPage).toHaveURL(/\/confirm\//);
  const number = (await shopPage.locator('body').textContent()).match(/[A-Z]-\d+|\d{4,}/)?.[0] ?? 'A-1';
  await shopPage.close();
  await handoff.getByRole('button', { name: 'Erledigt' }).click();
  await expect.poll(async () => (await (await request.get(`/api/orders/${order.id}`)).json()).confirmedByUser).toBe(true);
  expect(await claimOrder(request, order.id, { status: 'paid', number, totalCents: 1290 })).toMatch(/"status":"paid".* HTTP=200/);
  await expect(page.locator('.blk--order').last()).toContainText(number);
  await expect(page.locator('.chat-pay[data-status="paid"]').last()).toBeVisible();
  expect(await orderStatus(request, order.id)).toBe('paid');
});

test('bezahlen: eine abgebrochene Bestellung schließt die Bezahlkarte @step7', async ({ page, request }, testInfo) => {
  const theme = await begin(page, request, testInfo);
  const order = await orderUpToPayCard(page, request, `live-deny-${theme}-${Date.now()}`);
  await cancel(request, order);
  await expect(page.locator('.chat-pay[data-status="cancelled"]').last()).toBeVisible();
  await expect(page.locator('form.chat-pay[data-status="pending"]')).toHaveCount(0);
  await shot(page, 'live-bezahlen-abgelehnt-karte');
  expect(await page.locator('.chat-handoff').count()).toBe(0);
});

test('bezahlen: eine abgelaufene Bezahlkarte zahlt nicht mehr @step7', async ({ page, request }, testInfo) => {
  test.setTimeout(180000);
  const theme = await begin(page, request, testInfo);
  const order = await orderUpToPayCard(page, request, `live-exp-${theme}-${Date.now()}`);
  await expect.poll(() => orderStatus(request, order.id), { timeout: 110000, intervals: [2000] }).toBe('expired');
  await expect(page.locator('.chat-pay[data-status="expired"]').last()).toBeVisible();
  await shot(page, 'live-bezahlen-abgelaufen');
  // A late submit is refused and still pays nothing.
  const late = await request.post(`/api/orders/${order.id}/pay`, { data: { totalCents: 1290, card: { number: '4242424242424242', expiry: '12/99', cvc: '123', holder: 'Test User' } } });
  expect(late.status()).toBe(409);
  expect(await orderStatus(request, order.id)).toBe('expired');
});

test('bezahlen: anderer Preis am Bildschirm gibt eine neue Bezahlkarte, die alte zahlt nie @step7', async ({ page, request }, testInfo) => {
  test.setTimeout(120000);
  const theme = await begin(page, request, testInfo);
  const { order } = await payUpToHandoff(page, request, `live-price-${theme}-${Date.now()}`);
  await request.post(`/api/bots/${ctx.bot.id}/pause`, { data: { paused: false } }); // the user pressed Fortsetzen
  expect(await claimOrder(request, order.id, { status: 'price_changed', totalCents: 1490 })).toContain('"replaces"');
  expect(await orderStatus(request, order.id)).toBe('price_changed');
  const successor = await lastOrder(request);
  expect(successor.totalCents).toBe(1490);
  await expect(payCard(page)).toContainText('14,90');
  await shot(page, 'live-bezahlen-neuer-preis');
  await cancel(request, successor);
});

test('bezahlen: Gerade nicht auf der Übergabe zahlt nichts @step7', async ({ page, request }, testInfo) => {
  test.setTimeout(120000);
  const theme = await begin(page, request, testInfo);
  const { order, handoff } = await payUpToHandoff(page, request, `live-notnow-${theme}-${Date.now()}`);
  await handoff.getByRole('button', { name: 'Gerade nicht' }).click();
  await expect.poll(async () => await orderStatus(request, order.id)).not.toBe('paying');
  expect(['cancelled', 'unknown', 'expired']).toContain(await orderStatus(request, order.id));
  await shot(page, 'live-bezahlen-gerade-nicht');
});

test('geschenk: die Bezahlkarte nennt Empfänger und Kartentext, zu späte Lieferung wird abgelehnt @step7', async ({ page, request }, testInfo) => {
  const theme = await begin(page, request, testInfo);
  const body = { ...orderBody(`live-gift-${theme}-${Date.now()}`), gift: { recipient: 'Oma', message: 'Alles Gute zum Geburtstag', wrap: true, deliverBy: '2026-12-20' }, expectedDelivery: '2026-12-28' };
  const late = await runAsOrbi(request, [orbiCall('orders', body), 'echo END'].join('\n'));
  expect(late).toMatch(/"code":"gift_late".* HTTP=409/);
  expect(await page.locator('.chat-pay').count()).toBe(0); // nothing to pay for a gift that comes too late
  const ok = await runAsOrbi(request, [orbiCall('orders', { ...body, idemKey: `${body.idemKey}-ok`, expectedDelivery: '2026-12-18' }), 'echo END'].join('\n'));
  expect(ok).toContain('"status":"pending"');
  const order = await lastOrder(request);
  await expect(payCard(page)).toBeVisible();
  await expect(payCard(page)).toContainText('Oma');
  await expect(payCard(page)).toContainText('Alles Gute zum Geburtstag');
  await shot(page, 'live-geschenk-freigabe');
  await cancel(request, order);
});
