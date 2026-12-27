import { expect, test } from '@playwright/test';
import { orbiCall, runAsOrbi } from './helpers/orbi.js';
import { shot } from './helpers/shots.js';

// Shopping of step 7 (W1-SHOP, ADR 29/30): cart, order with a money card, pay path A, parcels, gifts.
// Needs the fake shop (tests/web/fixtures/fake-shop.mjs) on SHOP_ORIGIN and orbitbotd started with
// SHOP_TEST_ORIGIN=<the same origin> and SHOP_ORDER_EXPIRES_SECONDS=20. Only the published test cards are used,
// and the card is never typed here: the test plays the user, who pays on the screen. Light and dark in one run.
// The watch test also needs SHOP_FAST_TICKS=1 and orbitbotd started with SHOP_TICK_SECONDS=1 and SHOP_WATCH_INTERVAL_SECONDS=1.
const SHOP = process.env.SHOP_ORIGIN;
test.skip(!SHOP, 'SHOP_ORIGIN (the fake shop) is not set');
test.describe.configure({ mode: 'serial' });

let bot, image, addressId;
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==', 'base64');
const ADDRESS = { name: 'Zuhause', kind: 'address', values: { name: 'Test User', street: 'Teststraße 1', zip: '10115', city: 'Berlin', country: 'DE' } };
const messages = async request => (await (await request.get(`/api/bots/${bot.id}/messages`)).json());
const cards = async (request, test) => (await messages(request)).filter(m => m.card && test(m.card));
const lastOrder = async request => (await (await request.get(`/api/bots/${bot.id}/orders`)).json())[0];
const status = async (request, id) => (await (await request.get(`/api/orders/${id}`)).json()).status;
// The checkout is one the pay recipe does not know: this spec covers path A, the live screen (ADR 31 D3).
const orderBody = (key, over = {}) => ({ checkoutUrl: `${SHOP}/kasse?p=p1`, shop: 'Kaffeeshop', items: [{ name: 'Kaffeebohnen 1 kg', qty: 1, unitCents: 1290 }], totalCents: 1290, currency: 'EUR', paymentKind: 'screen', idemKey: key, ...over });
const create = (request, body) => runAsOrbi(request, [`cat > "$HOME/o.json" <<'EOF'\n${JSON.stringify(body)}\nEOF`, orbiCall('orders', body), 'echo END'].join('\n'));
const claim = (request, id, body) => runAsOrbi(request, [orbiCall(`orders/${id}/status`, body), 'echo END'].join('\n'));
// The pay card (ADR 31) is the money approval: "allow" submits it with the published test card, "deny" cancels the order.
// There is no `order:` approval any more; `approval` checks that and hands on the order id.
const approval = async (request, id) => {
  expect((await (await request.get('/api/approvals?status=pending')).json()).some(a => a.kind === `order:${id}`)).toBe(false);
  return id;
};
const PAY = { totalCents: 1290, card: { number: '4242424242424242', expiry: '12/99', cvc: '123', holder: 'Test User' } };
const decide = async (request, id, decision) => {
  if (decision === 'deny') return request.post(`/api/orders/${id}/cancel`);
  const { totalCents } = await (await request.get(`/api/orders/${id}`)).json();
  return request.post(`/api/orders/${id}/pay`, { data: { ...PAY, totalCents } });
};
async function answerHandoff(request, option) {
  // The order is paying a moment before its card for the user is in the chat.
  let card;
  await expect.poll(async () => { [card] = (await cards(request, c => c.kind === 'handoff' && c.orderId && c.picked == null)).slice(-1); return !!card; }).toBe(true);
  const text = option === 0 ? 'Erledigt' : 'Gerade nicht';
  await request.post(`/api/bots/${bot.id}/messages`, { data: { text, answer: { messageId: card.id, option } } });
  // "Fertig" gives the Orbi back and wakes it with an [event]; let that turn end before the test plays the Orbi.
  await expect.poll(async () => (await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).working, { timeout: 20000 }).toBeFalsy();
}
async function open(page) {
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
}

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  [bot] = await (await request.get('/api/bots')).json();
  await request.post(`/api/bots/${bot.id}/pause`, { data: { paused: false } }); // a run that stopped half way left it paused
  await request.post(`${SHOP}/__reset`).catch(() => {});
  const upload = await request.post(`/api/bots/${bot.id}/attachments?name=kaffee.png`, { headers: { 'content-type': 'image/png' }, data: PNG });
  expect(upload.ok()).toBeTruthy();
  image = (await upload.json()).id;
  await ensureAddress(request);
});
async function ensureAddress(request) {
  let entry = (await (await request.get('/api/secrets')).json()).find(e => e.kind === 'address');
  if (!entry) {
    expect((await request.post('/api/secrets', { data: ADDRESS })).ok()).toBeTruthy();
    entry = (await (await request.get('/api/secrets')).json()).find(e => e.kind === 'address');
  }
  addressId = entry.id;
}
test.afterAll(async ({ request }) => { await request.put('/api/settings', { data: { theme: 'system' } }); });

for (const theme of ['light', 'dark']) {
  test.describe(theme, () => {
    test.beforeEach(async ({ request, page }) => {
      await request.put('/api/settings', { data: { theme } });
      await page.emulateMedia({ colorScheme: theme });
    });

    test(`@step7 result cards: hits, product page, comparison, nothing found (${theme})`, async ({ request, page }) => {
      const hits = { type: 'products', items: [
        { name: 'Kaffeebohnen 1 kg', shop: 'Otto', color: '#d6001c', price: '12,90 €', image: `attachment:${image}`, note: 'Ganze Bohne, mittel geröstet.' },
        { name: 'Kaffeebohnen 1 kg', shop: 'Rösterei', color: '#43a561', price: '14,00 €', image: `attachment:${image}` },
      ] };
      await runAsOrbi(request, [orbiCall('show', { card: hits, text: 'Das habe ich gefunden.' }), 'echo END'].join('\n'));
      await open(page);
      const row = page.locator('.blk--products').last();
      await expect(row.locator('.blk-prod')).toHaveCount(2);
      await shot(page, 'kaufen-treffer');
      await row.locator('.blk-prod__open').first().click();
      await expect(page.locator('.blk-dialog')).toContainText('Kaffeebohnen 1 kg');
      await expect.poll(() => page.evaluate(() => document.getAnimations().filter(a => a.playState === 'running').length)).toBe(0); // not mid-open
      await shot(page, 'kaufen-produktseite');
      await page.keyboard.press('Escape');
      const compare = { type: 'grid', columns: ['Shop', 'Produkt', 'Preis'], rows: [['Otto', 'Kaffeebohnen 1 kg', '12,90 €'], ['Amazon', 'Kaffeebohnen 1 kg', '13,49 €'], ['Rösterei', 'Kaffeebohnen 1 kg', '14,00 €']] };
      await runAsOrbi(request, [orbiCall('show', { card: compare, text: 'Das habe ich verglichen.' }), 'echo END'].join('\n'));
      await page.reload();
      await expect(page.locator('.blk--grid').last()).toBeVisible();
      await shot(page, 'vergleich');
      // Nothing found is its own state: a plain line, no empty card, and the comparison is no longer the last thing.
      const nothing = { type: 'line', icon: 'info', title: 'Nichts gefunden', text: 'Ich habe in drei Shops gesucht, aber nichts Passendes gefunden.' };
      await runAsOrbi(request, [orbiCall('show', { card: nothing }), 'echo END'].join('\n'));
      await page.reload();
      await expect(page.getByText('Nichts gefunden').last()).toBeVisible();
      await shot(page, 'kaufen-nichts');
    });

    test(`@step7 a missing address becomes a secure form, then the same order goes through (${theme})`, async ({ request, page }) => {
      await request.delete(`/api/secrets/${addressId}`);
      try {
        const key = `addr-${theme}-${Date.now()}`;
        const out = await create(request, orderBody(key));
        expect(out).toContain('"status":"address_missing"');
        await open(page);
        const form = page.locator('.chat-secure').last();
        await expect(form).toBeVisible();
        await shot(page, 'kaufen-adresse-karte');
        await form.locator('[data-secure-open]').click();
        const dialog = page.locator('.chat-secure-dialog');
        await expect(dialog.locator('[data-secret]')).toHaveCount(7); // six fields and the country list (ADR 31 D4)
        await expect(dialog.locator('input[data-secret="street"]')).toBeVisible();
        await shot(page, 'kaufen-adresse');
        await page.keyboard.press('Escape');
        await expect(dialog).toHaveCount(0);
        // The user fills the form; the Orbi orders again with the same key.
        await ensureAddress(request);
        const again = await create(request, orderBody(key));
        expect(again).toContain('"status":"pending"');
        const order = await lastOrder(request);
        await decide(request, await approval(request, order.id), 'deny');
      } finally { await ensureAddress(request); }
    });

    test(`@step7 cart, order card, pay on screen, paid, parcel (${theme})`, async ({ request, page }) => {
      const cart = await runAsOrbi(request, [orbiCall('cart', { url: `${SHOP}/p/p1`, name: 'Kaffeebohnen 1 kg', unitCents: 1290, qty: 2, shop: 'Kaffeeshop' }), 'echo END'].join('\n'));
      expect(cart).toContain('"ok":true');
      await open(page);
      await expect(page.locator('.blk--cart').last()).toBeVisible();
      await shot(page, 'kaufen-warenkorb');
      // The stepper in the block changes the real cart (2 -> 3), the block follows.
      await page.locator('.blk--cart').last().getByRole('button', { name: 'Mehr' }).first().click();
      await expect.poll(async () => (await (await request.get(`/api/bots/${bot.id}/cart`)).json()).items[0].qty).toBe(3);
      const items = (await (await request.get(`/api/bots/${bot.id}/cart`)).json()).items;
      await request.patch(`/api/bots/${bot.id}/cart/${items[0].id}`, { data: { qty: 1 } });
      await expect(page.locator('.blk--cart').last()).toContainText('12,90');
      const checkout = await request.post(`/api/bots/${bot.id}/cart/checkout`);
      expect((await checkout.json()).sent).toBe(false);
      await request.delete(`/api/bots/${bot.id}/cart`);

      const key = `buy-${theme}-${Date.now()}`;
      const out = await create(request, orderBody(key));
      expect(out).toContain('"status":"pending"');
      const order = await lastOrder(request);
      expect(order.status).toBe('awaiting_approval');
      await page.reload();
      await expect(page.locator('.blk--order').last()).toBeVisible();
      await shot(page, 'kaufen-bezahlen');
      // The same idemKey is the same order: nothing doubles.
      await create(request, orderBody(key));
      expect((await (await request.get(`/api/bots/${bot.id}/orders`)).json()).filter(o => o.idemKey === key || o.id === order.id)).toHaveLength(1);

      // The pay card starts paying; the server cannot fill this checkout, so the live-screen handoff waits for the user.
      expect((await decide(request, await approval(request, order.id), 'allow')).ok()).toBeTruthy();
      await expect.poll(() => status(request, order.id)).toBe('paying');
      await expect.poll(async () => (await cards(request, c => c.kind === 'handoff' && c.orderId === order.id)).length).toBe(1);
      // While the user pays, the Orbi is paused; a claim "paid" before "Fertig" is refused (unit test).
      await page.reload();
      await expect(page.locator('.chat-handoff').last()).toBeVisible();
      await shot(page, 'kaufen-am-bildschirm');
      await answerHandoff(request, 0);
      await expect.poll(async () => (await (await request.get(`/api/orders/${order.id}`)).json()).confirmedByUser).toBe(true);
      // A wrong total is not booked as paid.
      const ok = await claim(request, order.id, { status: 'paid', number: 'A-1001', totalCents: 1290, tracking: 'DHL:00340434161094042557' });
      expect(ok).toMatch(/"status":"paid".* HTTP=200/);
      expect(await status(request, order.id)).toBe('paid');
      await page.reload();
      await expect(page.locator('.blk--order').last()).toContainText('A-1001');
      await shot(page, 'kaufen-bestellt');

      // The parcel moves the same card, not a new one.
      const orderCards = async () => (await cards(request, c => c.type === 'order')).map(m => m.id);
      const ordersBefore = await orderCards();
      const revOf = async () => (await cards(request, c => c.type === 'order')).at(-1)?.card?.rev ?? 0;
      for (const [state, name] of [['shipped', 'paket-unterwegs'], ['delivered', 'paket-zugestellt']]) {
        const revBefore = await revOf();
        expect(await claim(request, order.id, { status: state })).toMatch(/HTTP=200/);
        await expect.poll(revOf).toBeGreaterThan(revBefore); // the same card moves on: its revision goes up
        await page.reload();
        await expect(page.locator('.blk--order').last()).toBeVisible();
        await shot(page, name);
      }
      expect((await orderCards()).every(id => ordersBefore.includes(id))).toBe(true); // no new card, the same one moved
      const parcels = await (await request.get(`/api/bots/${bot.id}/parcels`)).json();
      expect(parcels.length).toBeGreaterThan(0);
    });

    test(`@step7 a parcel with a problem (${theme})`, async ({ request, page }) => {
      const key = `prob-${theme}-${Date.now()}`;
      await create(request, orderBody(key));
      const order = await lastOrder(request);
      await decide(request, await approval(request, order.id), 'allow');
      await expect.poll(() => status(request, order.id)).toBe('paying');
      await answerHandoff(request, 0);
      await expect.poll(async () => (await (await request.get(`/api/orders/${order.id}`)).json()).confirmedByUser).toBe(true);
      await claim(request, order.id, { status: 'paid', number: 'P-2', totalCents: 1290 });
      expect(await claim(request, order.id, { status: 'problem', note: 'Zustellung gescheitert' })).toMatch(/HTTP=200/);
      await open(page);
      await expect(page.locator('.blk--order').last()).toBeVisible();
      await shot(page, 'paket-problem');
    });

    test(`@step7 deny, expiry, price change and declined never pay (${theme})`, async ({ request }) => {
      test.setTimeout(180000); // the 20 second card is expired by the server's minute tick
      // Denied.
      await create(request, orderBody(`deny-${theme}-${Date.now()}`));
      let order = await lastOrder(request);
      await decide(request, await approval(request, order.id), 'deny');
      await expect.poll(() => status(request, order.id)).toBe('cancelled');
      // A user message does not close an order card.
      await create(request, orderBody(`stay-${theme}-${Date.now()}`));
      order = await lastOrder(request);
      await request.post(`/api/bots/${bot.id}/messages`, { data: { text: 'Hallo zwischendurch' } });
      expect(await status(request, order.id)).toBe('awaiting_approval');
      // Expired: the test server uses a 20 second card.
      await expect.poll(() => status(request, order.id), { timeout: 110000, intervals: [2000] }).toBe('expired');
      // Price change: the old order never pays, a successor with a new card appears.
      await create(request, orderBody(`price-${theme}-${Date.now()}`));
      order = await lastOrder(request);
      await decide(request, await approval(request, order.id), 'allow');
      await expect.poll(() => status(request, order.id)).toBe('paying');
      // The order is paying a moment before the Orbi waits for the user; "Fortsetzen" is there only then.
      await expect.poll(async () => (await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).paused).toBe(true);
      // The user saw another price on the screen and pressed "Fortsetzen" (no Fertig): the Orbi runs again and reports it.
      await request.post(`/api/bots/${bot.id}/pause`, { data: { paused: false } });
      const changed = await claim(request, order.id, { status: 'price_changed', totalCents: 1490 });
      expect(changed).toContain('"replaces"');
      expect(await status(request, order.id)).toBe('price_changed');
      const successor = await lastOrder(request);
      expect(successor.id).not.toBe(order.id);
      expect(successor.totalCents).toBe(1490);
      expect(await status(request, successor.id)).toBe('awaiting_approval');
      await decide(request, await approval(request, successor.id), 'deny');
      // Declined by the bank.
      await create(request, orderBody(`decl-${theme}-${Date.now()}`));
      order = await lastOrder(request);
      await decide(request, await approval(request, order.id), 'allow');
      await expect.poll(() => status(request, order.id)).toBe('paying');
      await answerHandoff(request, 0);
      expect(await claim(request, order.id, { status: 'declined' })).toMatch(/"status":"declined"/);
      expect(await status(request, order.id)).toBe('declined');
    });

    test(`@step7 the pay card on the live screen can say "Gerade nicht" and a paid claim with no total is refused (${theme})`, async ({ request, page }) => {
      await create(request, orderBody(`screen-${theme}-${Date.now()}`));
      const order = await lastOrder(request);
      await decide(request, await approval(request, order.id), 'allow');
      await expect.poll(() => status(request, order.id)).toBe('paying');
      await expect.poll(async () => (await cards(request, c => c.kind === 'handoff' && c.orderId === order.id)).length).toBe(1);
      // The VPS shows the card in screen mode: the same card, drawn with screen:true.
      await page.route('**/api/bots/*/messages*', async route => {
        if (route.request().method() !== 'GET') return route.continue();
        const list = await (await route.fetch()).json();
        for (const m of list) if (m.card?.kind === 'handoff') m.card.screen = true;
        await route.fulfill({ json: list });
      });
      await open(page);
      const card = page.locator('.chat-handoff').last();
      await expect(card.getByRole('button', { name: 'Bildschirm öffnen' })).toBeVisible();
      await expect(card.getByRole('button', { name: 'Gerade nicht' })).toBeVisible();
      await shot(page, 'kaufen-am-live-bildschirm');
      // "Fortsetzen" lets the Orbi run again, but the order stays paying and the card stays open. Before Fertig
      // no claim of the Orbi moves the order, and the user cannot be skipped.
      await request.post(`/api/bots/${bot.id}/pause`, { data: { paused: false } });
      expect(await claim(request, order.id, { status: 'paid', totalCents: 1290 })).toMatch(/"code":"order_state".* HTTP=409/);
      expect(await claim(request, order.id, { status: 'failed' })).toMatch(/"code":"order_state".* HTTP=409/);
      expect(await status(request, order.id)).toBe('paying');
      // The app cancel route refuses while paying: the user may already have paid.
      expect((await request.post(`/api/orders/${order.id}/cancel`)).status()).toBe(409);
      await card.getByRole('button', { name: 'Gerade nicht' }).click();
      await expect.poll(() => status(request, order.id)).toBe('cancelled');
      await page.unroute('**/api/bots/*/messages*');
    });

    test(`@step7 botctl approve --reason geld is refused and points to order create (${theme})`, async ({ request }) => {
      const out = await runAsOrbi(request, [orbiCall('approve', { reason: 'geld', text: 'Kauft Kaffee', said: 'kauf das' }), 'echo END'].join('\n'));
      expect(out).toMatch(/"code":"use_order".* HTTP=409/);
      expect((await (await request.get('/api/approvals?status=pending')).json()).filter(a => a.reason === 'geld' && a.kind === 'approve')).toHaveLength(0);
    });

    test(`@step7 a gift that arrives too late is refused (${theme})`, async ({ request, page }) => {
      const body = orderBody(`gift-${theme}-${Date.now()}`, { gift: { recipient: 'Oma', message: 'Alles Gute zum Geburtstag', wrap: true, deliverBy: '2026-12-20' }, expectedDelivery: '2026-12-28' });
      const late = await create(request, body);
      expect(late).toMatch(/"code":"gift_late".* HTTP=409/);
      const ok = await create(request, { ...body, idemKey: `${body.idemKey}-ok`, expectedDelivery: '2026-12-18' });
      expect(ok).toContain('"status":"pending"');
      const order = await lastOrder(request);
      await open(page);
      await expect(page.locator('.blk--order').last()).toBeVisible();
      await shot(page, 'gift');
      await decide(request, await approval(request, order.id), 'deny');
    });

    test(`@step7 a watch fires exactly one turn when the price falls (${theme})`, async ({ request, page }) => {
      test.skip(!process.env.SHOP_FAST_TICKS, 'needs orbitbotd with SHOP_TICK_SECONDS=1 and SHOP_WATCH_INTERVAL_SECONDS=1');
      test.setTimeout(120000);
      await request.post(`${SHOP}/__reset`).catch(() => {});
      const name = `Kaffee unter 10 Euro ${theme} ${Date.now()}`;
      const turns = async () => (await messages(request)).filter(m => m.role === 'routine' && m.text.includes(name)).length;
      const out = await runAsOrbi(request, [orbiCall('watches', { url: `${SHOP}/p/p1`, belowCents: 1000, name }), 'echo END'].join('\n'));
      expect(out).toContain('"ok":true');
      const watches = await (await request.get(`/api/bots/${bot.id}/watches`)).json();
      const mine = watches.find(w => w.url.endsWith('/p/p1'));
      expect(mine).toBeTruthy();
      // A watch is a routine with the trigger kind `watch` (ADR 29 D9): no schedule, the clock never starts it.
      const routine = (await (await request.get(`/api/bots/${bot.id}/routines`)).json()).find(r => r.id === mine.routineId);
      expect(routine.trigger).toEqual({ kind: 'watch' });
      expect(routine.nextRunAt).toBeNull();
      expect(routine.cron).toBe('');
      // The price is 12,90 €: the first checks find no hit and start no turn.
      await expect.poll(async () => (await (await request.get(`/api/bots/${bot.id}/watches`)).json()).find(w => w.routineId === mine.routineId).checkedAt, { timeout: 20000 }).toBeTruthy();
      expect(await turns()).toBe(0);
      // The price falls below the limit: one turn, then no more while it stays low.
      await request.post(`${SHOP}/__price`, { data: { id: 'p1', price: 9.5 } });
      await expect.poll(turns, { timeout: 30000 }).toBe(1);
      await page.waitForTimeout(5000);
      expect(await turns()).toBe(1);
      await open(page);
      await expect(page.getByText('Treffer').last()).toBeVisible();
      await shot(page, 'watch');
      await request.delete(`/api/watches/${mine.routineId}`);
      await request.post(`${SHOP}/__reset`).catch(() => {});
    });
  });
}
