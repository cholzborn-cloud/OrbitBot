import { expect, test } from '@playwright/test';
import { orbiCall, runAsOrbi, runAsRoutine } from './helpers/orbi.js';
import { openRoutines } from './helpers.js';
import { shot } from './helpers/shots.js';
import { ADDRESS, CARD, ensureEntry } from './helpers/step7.js';

// Step 7, a routine buys by itself (W2-SELFBUY, ADR 30): the grant card, a purchase inside the limit, over the limit,
// revoke, and the three bookings (flight, hotel, train) that end in an order block.
// Needs the fake shop (tests/web/fixtures/fake-shop.mjs) on SHOP_ORIGIN and orbitbotd started with
// ORBITBOT_TEST_MODE=1 and SHOP_TEST_ORIGIN=<the same origin>. Only the published test card 4242 4242 4242 4242 is
// used; the test never types a card number into a page, the server's pay container does.
const SHOP = process.env.SHOP_ORIGIN;
test.skip(!SHOP, 'SHOP_ORIGIN (the fake shop) is not set');
test.describe.configure({ mode: 'serial' });

let bot;
const messages = async request => (await (await request.get(`/api/bots/${bot.id}/messages`)).json());
const cards = async (request, test) => (await messages(request)).filter(m => m.card && test(m.card));
const orders = async request => (await (await request.get(`/api/bots/${bot.id}/orders`)).json());
const orderBody = (key, over = {}) => ({ checkoutUrl: `${SHOP}/checkout?p=p1`, shop: 'Kaffeeshop', items: [{ name: 'Kaffeebohnen 1 kg', qty: 1, unitCents: 1290 }], totalCents: 1290, currency: 'EUR', paymentKind: 'screen', idemKey: key, addressEntry: ADDRESS.name, ...over }); // fixed address: another test may have set a new default (pay card "Neue Adresse")
const pending = async (request, kind) => (await (await request.get('/api/approvals?status=pending')).json()).findLast(a => a.kind.startsWith(kind));
const decide = (request, a, decision) => request.post(`/api/approvals/${a.id}`, { data: { decision } });
// A purchase has no `order:` approval any more (ADR 31): the user cancels its pay card, or pays it with the test card.
const cancelOrder = async (request, id) => expect((await request.post(`/api/orders/${id}/cancel`)).ok()).toBeTruthy();
const payOrder = (request, order, card = { number: '4242424242424242', expiry: '12/99', cvc: '123', holder: 'Test User' }) =>
  request.post(`/api/orders/${order.id}/pay`, { data: { totalCents: order.totalCents, card } });
const shopOrders = async request => (await (await request.get(`${SHOP}/__orders`)).json()).orders;
const claim = (id, body) => orbiCall(`orders/${id}/status`, body);

/** The Orbi is idle and stays idle: the wake-up turn after an "Erlauben" has ended, so it cannot take the next script. */
async function settled(request) {
  const idle = async () => !(await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).working;
  await expect.poll(idle, { timeout: 30000 }).toBe(true);
  await new Promise(resolve => setTimeout(resolve, 2500));
  await expect.poll(idle, { timeout: 30000 }).toBe(true);
}
const orderCall = body => [`${orbiCall('orders', body)}`, 'echo END'].join('\n');

async function open(page) {
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
}
async function newRoutine(request, name) {
  const made = await request.post(`/api/bots/${bot.id}/routines`, { data: { name, instruction: 'Bestell Kaffeebohnen nach.', cron: '0 8 1 1 *' } });
  expect(made.ok()).toBeTruthy();
  return (await made.json()).id;
}
const grantBody = (routineId, over = {}) => ({ routineId, perOrderCents: 1500, perMonthCents: 4500, origin: SHOP, what: 'Kaffeebohnen', days: 30, address: ADDRESS.name, ...over });

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  [bot] = await (await request.get('/api/bots')).json();
  await request.post(`/api/bots/${bot.id}/pause`, { data: { paused: false } });
  expect((await request.post(`${SHOP}/__reset`)).ok()).toBeTruthy();
  await ensureEntry(request, ADDRESS);
  await ensureEntry(request, CARD);
});
test.afterAll(async ({ request }) => { await request.put('/api/settings', { data: { theme: 'system' } }); });

for (const theme of ['light', 'dark']) {
  test.describe(theme, () => {
    test.beforeEach(async ({ request, page }) => {
      await request.put('/api/settings', { data: { theme } });
      await page.emulateMedia({ colorScheme: theme });
    });

    test(`@step7 the grant card asks once, a routine buys inside the limit, revoke ends it (${theme})`, async ({ request, page }) => {
      test.setTimeout(150000);
      expect((await request.post(`${SHOP}/__reset`)).ok()).toBeTruthy();
      const routineId = await newRoutine(request, `Kaffee nachbestellen ${theme}`);

      // 1. The Orbi asks for the limit: one money card, one "Erlauben", no "Immer erlauben".
      const asked = await runAsOrbi(request, [orbiCall('grants', grantBody(routineId, { payment: 'Testkarte', address: 'Zuhause' })), 'echo END'].join('\n'));
      expect(asked).toContain('"status":"pending"');
      const grantCard = await pending(request, 'grant:');
      expect(grantCard).toBeTruthy();
      expect(JSON.stringify(grantCard)).not.toContain('Immer erlauben');
      await open(page);
      const card = page.locator('.chat-approval').last();
      await expect(card).toBeVisible();
      await expect(card.locator('.fg-what')).toContainText('höchstens 15,00 € pro Kauf');
      await expect(card.getByRole('button', { name: 'Immer erlauben' })).toHaveCount(0);
      await expect(card.getByRole('button', { name: 'Erlauben', exact: true })).toBeVisible();
      await shot(page, 'selbst-kaufen-fragen');

      // Before Erlauben nothing may be bought: a routine order while the grant card is pending gets the normal card.
      const early = await runAsRoutine(request, routineId, orderCall(orderBody(`early-${theme}-${Date.now()}`)));
      expect(early).toContain('"status":"pending"');
      const earlyOrder = (await orders(request))[0];
      expect(earlyOrder.status).toBe('awaiting_approval');
      expect(await shopOrders(request)).toHaveLength(0);
      await cancelOrder(request, earlyOrder.id);
      const outcome = (await decide(request, grantCard, 'allow'));
      expect(outcome.ok()).toBeTruthy();
      const { grant } = await (await request.get(`/api/routines/${routineId}/grant`)).json();
      expect(grant.state).toBe('active');
      expect(grant.text).toContain('Darf kaufen');
      await settled(request);

      // 2. A routine run orders inside the limit. The loopback fixture accepts a blank security code, so the
      // routine pays by itself: one order in the shop, no pay card and no successor order.
      const bought = await runAsRoutine(request, routineId, orderCall(orderBody(`selfbuy-${theme}-${Date.now()}`)));
      expect(bought).toContain('"status":"paying"');
      await expect.poll(async () => (await shopOrders(request)).length, { timeout: 60000 }).toBe(1);
      expect((await orders(request))[0].replaces).toBeFalsy(); // this run's order, no successor (other tests' orders may have one)
      await open(page);
      expect((await orders(request))[0].status).not.toBe('awaiting_approval'); // no pay card for this order
      await shot(page, 'selbst-kaufen-gekauft');
      expect((await shopOrders(request))[0].last4).toBe('4242');
      await expect(page.locator('.blk--order').last()).toBeVisible();
      await settled(request);

      // 2b. The same order from a run started by hand ("Jetzt ausführen") must not use the grant: the normal card, nothing paid (ADR 30).
      const manual = await runAsRoutine(request, routineId, orderCall(orderBody(`manual-${theme}-${Date.now()}`)), { trigger: 'manual' });
      expect(manual).toContain('"status":"pending"');
      const manualOrder = (await orders(request))[0];
      expect(manualOrder.status).toBe('awaiting_approval');
      expect(await shopOrders(request)).toHaveLength(1);
      await cancelOrder(request, manualOrder.id);

      // 3. Over the limit (one cent more than 15,00 €): the normal approval card, nothing paid.
      const over = await runAsRoutine(request, routineId, orderCall(orderBody(`over-${theme}-${Date.now()}`, { items: [{ name: 'Kaffeebohnen 5 kg', qty: 1, unitCents: 1501 }], totalCents: 1501 })));
      expect(over).toContain('"status":"pending"');
      const overOrder = (await orders(request))[0];
      expect(overOrder.status).toBe('awaiting_approval');
      expect(await shopOrders(request)).toHaveLength(1);
      await cancelOrder(request, overOrder.id);

      // 4. Revoke: the app button ends it, the next order asks again.
      await page.goto(`/#bot=${bot.id}`);
      expect((await request.delete(`/api/routines/${routineId}/grant`)).ok()).toBeTruthy();
      expect((await (await request.get(`/api/routines/${routineId}/grant`)).json()).grant).toBeNull();
      const after = await runAsRoutine(request, routineId, orderCall(orderBody(`revoked-${theme}-${Date.now()}`)));
      expect(after).toContain('"status":"pending"');
      const last = (await orders(request))[0];
      expect(last.status).toBe('awaiting_approval');
      await cancelOrder(request, last.id);
      expect(await shopOrders(request)).toHaveLength(1);
      await request.delete(`/api/routines/${routineId}`);
    });

    test(`@step7 one cent over the monthly limit gives the normal card (${theme})`, async ({ request }) => {
      test.setTimeout(150000);
      expect((await request.post(`${SHOP}/__reset`)).ok()).toBeTruthy();
      const routineId = await newRoutine(request, `Kaffee Monat ${theme}`);
      const asked = await runAsOrbi(request, [orbiCall('grants', grantBody(routineId, { perMonthCents: 2579, payment: 'Testkarte', address: 'Zuhause' })), 'echo END'].join('\n'));
      expect(asked).toContain('"status":"pending"');
      expect((await decide(request, await pending(request, 'grant:'), 'allow')).ok()).toBeTruthy();
      await settled(request);
      // 12,90 € fits into 25,79 €.
      const first = await runAsRoutine(request, routineId, orderCall(orderBody(`month1-${theme}-${Date.now()}`)));
      expect(first).toContain('"status":"paying"');
      await expect.poll(async () => (await orders(request))[0]?.status, { timeout: 60000 }).toBe('paid');
      expect(await shopOrders(request)).toHaveLength(1);
      await settled(request);
      // The second 12,90 € would make 25,80 € in the month: exactly 1 cent over the monthly limit, so the normal card.
      const second = await runAsRoutine(request, routineId, orderCall(orderBody(`month2-${theme}-${Date.now()}`)));
      expect(second).toContain('"status":"pending"');
      const o2 = (await orders(request))[0];
      expect(o2.status).toBe('awaiting_approval');
      expect(await cards(request, c => c.kind === 'payCard' && c.orderId === o2.id)).toHaveLength(1);
      expect(await shopOrders(request)).toHaveLength(1);
      await cancelOrder(request, o2.id);
      await request.delete(`/api/routines/${routineId}/grant`);
      await request.delete(`/api/routines/${routineId}`);
    });

    test(`@step7 the routine list shows the grant line and a Widerrufen button (${theme})`, async ({ request, page }) => {
      const routineId = await newRoutine(request, `Kaffee Liste ${theme}`);
      const asked = await runAsOrbi(request, [orbiCall('grants', grantBody(routineId, { payment: 'Testkarte', address: 'Zuhause' })), 'echo END'].join('\n'));
      expect(asked).toContain('"status":"pending"');
      await decide(request, await pending(request, 'grant:'), 'allow');
      await settled(request);
      await open(page);
      await openRoutines(page);
      const row = page.locator(`#rtAll [data-routine="${routineId}"]`);
      await expect(row).toBeVisible();
      await row.locator('[data-expand]').first().click();
      await expect(row.locator('.rt-grant')).toContainText('Darf kaufen: bis 15,00 € pro Kauf, 45,00 € im Monat');
      await row.getByRole('button', { name: 'Widerrufen' }).click();
      await shot(page, 'selbst-kaufen-liste');
      await page.getByRole('alertdialog').getByRole('button', { name: 'Widerrufen' }).click();
      await expect.poll(async () => (await (await request.get(`/api/routines/${routineId}/grant`)).json()).grant).toBeNull();
      await request.delete(`/api/routines/${routineId}`);
    });

    for (const [kind, shop, name, shotName] of [
      ['flug', 'TAP Air Portugal', 'Flug TP 553 Berlin nach Lissabon', 'flug-buchen-bestellt'],
      ['hotel', 'Hotel Alfama', 'Hotel Alfama, 3 Nächte', 'hotel-buchen-bestellt'],
      ['zug', 'Deutsche Bahn', 'Zug Berlin nach München', 'zug-bestellt'],
    ]) {
      test(`@step7 booking a ${kind}: pay card, the user pays on the screen, Fertig, order block (${theme})`, async ({ request, page }) => {
        test.setTimeout(120000);
        const key = `${kind}-${theme}-${Date.now()}`;
        // A checkout the pay recipe does not know: the pay card hands the live screen to the user (path A).
        const out = await runAsOrbi(request, orderCall(orderBody(key, { shop, items: [{ name, qty: 1, unitCents: 8900 }], totalCents: 8900, checkoutUrl: `${SHOP}/kasse?p=p1` })));
        expect(out).toContain('"status":"pending"');
        const order = (await orders(request))[0];
        expect(order.status).toBe('awaiting_approval');
        expect((await payOrder(request, order)).ok()).toBeTruthy();
        await expect.poll(async () => (await (await request.get(`/api/orders/${order.id}`)).json()).status).toBe('paying');
        // The order is paying a moment before its card for the user is in the chat.
        let handoff;
        await expect.poll(async () => { [handoff] = (await cards(request, c => c.kind === 'handoff' && c.orderId === order.id)).slice(-1); return !!handoff; }).toBe(true);
        await request.post(`/api/bots/${bot.id}/messages`, { data: { text: 'Erledigt', answer: { messageId: handoff.id, option: 0 } } });
        await expect.poll(async () => (await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).working, { timeout: 20000 }).toBeFalsy();
        const done = await runAsOrbi(request, [claim(order.id, { status: 'paid', number: `B-${kind.toUpperCase()}-1`, totalCents: 8900 }), 'echo END'].join('\n'));
        expect(done).toMatch(/"status":"paid"/);
        await open(page);
        await expect(page.locator('.blk--order').last()).toContainText(`B-${kind.toUpperCase()}-1`);
        await expect(page.locator('.blk--order').last()).toContainText(shop);
        await shot(page, shotName);
      });
    }
  });
}
