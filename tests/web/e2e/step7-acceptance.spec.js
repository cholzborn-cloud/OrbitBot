import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { openRoutines } from './helpers.js';
import { orbiCall, runAsOrbi, runAsRoutine } from './helpers/orbi.js';
import { existsSync, rmSync, writeFileSync } from './helpers/remote.js';
import { applyTheme } from './helpers/shots.js';
import { memoryTest } from './helpers/memory-test.js';
import {
  ADDRESS, CARD, COMPOSIO, PNG, SCREEN_CHECKOUT, SHOP, allowAndHandoff, approvalCard, askCalendar, askToBuy, both, buy, buyOnScreen, calendarCard, cardsOf, claimOrder,
  createOrder, ctx, dropCalendarRules, endRun, ensureEntry, fake, flights, fresh, home, hotels, idle, lastBlock, lastOrder, messages, nextRun, noViolations,
  openChat, orbiGet, orderBody, orderStatus, payCard, payWithCard, places, pollMail, runEnded, useBot, waitForFile,
} from './helpers/step7.js';

// Final acceptance of step 7 (W3-ACCEPT): one user, one chat, every flow in order, each with one error case. The user
// clicks (Erlauben, Ablehnen, Fertig, Senden, Gerade nicht) and pays only on the loopback fake shop with the PUBLISHED test
// cards; the Orbi is the fake `claude` running a script. No real money, no real shop, no real mail.
// The flows run in one serial order and later ones use what earlier ones left (the paid order is the parcel of paket).
// Local runs require both stand-ins. The separate live test config may omit a stand-in.
// Shots: tests/web/gallery/shots/step7/{light,dark}/accept-<flow>[-fehler].png (helpers/shots.js).
// Local:  playwright.config.js starts a fresh shop and mailbox per browser.
// Live:   ORBITBOT_TEST_URL=... npx playwright test -c tests/web/live/step7.config.js step7-acceptance
test.describe.configure({ mode: 'serial' });

const data = () => process.env.E2E_DATA;
const FAKE_TRAVEL = `http://127.0.0.1:${process.env.E2E_TRAVEL_PORT || Number(process.env.E2E_PORT || '7431') + 100}`;
const LOCAL = !process.env.ORBITBOT_TEST_URL || !!process.env.E2E_TRAVEL_PORT; // the fake travel service is reachable
let image, composio = '', paid, mailRoutine;

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, name: 'Test' } });
  await useBot(request);
  if (ctx.bot.takeover) await request.post(`/api/bots/${ctx.bot.id}/teach`, { data: { on: false } }); // a stopped run can leave a lesson open
  await request.post(`/api/bots/${ctx.bot.id}/pause`, { data: { paused: false } });
  const upload = await request.post(`/api/bots/${ctx.bot.id}/attachments?name=hotel.png`, { headers: { 'content-type': 'image/png' }, data: PNG });
  expect(upload.ok()).toBeTruthy();
  image = (await upload.json()).id;
  if (SHOP) {
    expect((await request.post(`${SHOP}/__reset`)).ok()).toBeTruthy();
    await ensureEntry(request, ADDRESS);
    await ensureEntry(request, CARD);
  }
  try {
    await fake('/__accounts');
    const saved = await request.put('/api/setup/composio', { data: { key: 'ak_valid_test_key_123' } });
    if (!saved.ok()) composio = 'the server does not talk to the fake Composio (start it with COMPOSIO_API_URL)';
  } catch { composio = `the fake Composio is not running on ${COMPOSIO}`; }
  if (!process.env.ORBITBOT_TEST_URL && composio) throw new Error(composio);
});
test.afterAll(async ({ request }) => { await request.put('/api/settings', { data: { theme: 'system' } }); });
test.beforeEach(async ({ request, page }, testInfo) => {
  await idle(request); // the run of the test before must be over before the next script is left for the Orbi
  await applyTheme(request, page, testInfo);
});

const needShop = () => test.skip(!SHOP, 'SHOP_ORIGIN (the fake shop) is not set');
const needMail = () => test.skip(!!composio, composio);
const mailFlow = () => { needMail(); test.skip(!mailRoutine, 'mail-routine did not set up the trigger'); };
/** The user does not pay: the order is cancelled and its pay card closes (nothing reaches the shop). */
async function refuse(page, request, order) {
  expect((await request.post(`/api/orders/${order.id}/cancel`)).ok()).toBeTruthy();
  await expect.poll(() => orderStatus(request, order.id)).toBe('cancelled');
  await expect(page.locator(`.chat-pay[data-status="cancelled"]`).last()).toBeVisible();
}
const settle = async request => { await idle(request); await new Promise(resolve => setTimeout(resolve, 2500)); await idle(request); };

// ---------------------------------------------------------------- 1. mail-routine
/** `botctl app POST <path>`: the Orbi uses the app's own route, as for a mail trigger (the Orbi's `routines` route refuses one). */
const appCall = (path, body) => `/usr/bin/curl -s -w ' HTTP=%{http_code}\\n' -X POST -H "Authorization: Bearer $ORBITBOT_TOKEN" -H 'Content-Type: application/json' -d '${JSON.stringify(body).replaceAll("'", "'\\''")}' "$ORBITBOT_URL/api/orbi/app/${path}"`;
test('1 mail-routine: without a mailbox the Orbi asks to connect, with one the routine row says "Bei neuer Mail" @step7', async ({ page, request }) => {
  needMail();
  await fresh(request);
  for (const old of await (await request.get(`/api/bots/${ctx.bot.id}/routines`)).json()) await request.delete(`/api/routines/${old.id}`);
  await fake('/__reset', {});
  // Error case: no mailbox. The routine is refused and the Orbi shows the connect card.
  await fake('/__accounts', { accounts: [] });
  const refused = await request.post(`/api/bots/${ctx.bot.id}/routines`, { data: { name: 'Post', instruction: 'x', trigger: { kind: 'mail', toolkit: 'gmail' } } });
  expect(refused.status()).toBe(400);
  expect((await refused.json()).code).toBe('mail_account_missing');
  nextRun([orbiCall('plugins/connect', { plugin: 'gmail' }), 'echo END'].join('\n'));
  await request.post(`/api/bots/${ctx.bot.id}/messages`, { data: { text: 'Lies meine Mails' } });
  await runEnded();
  endRun();
  await idle(request);
  await openChat(page);
  const connect = page.locator('.chat-card.narrow:has(a[href*="fake.invalid"])').last();
  await expect(connect).toBeVisible();
  await both(page, 'accept-mail-routine-fehler');
  // The user connects the mailbox; the routine is made and its row shows the trigger.
  await fake('/__reset', {});
  // The Orbi makes the routine itself (as in chat) and posts the status line; a mail routine has no clock, so no nextRunAt.
  const line = { type: 'line', icon: 'clock', title: 'Routine erstellt', text: 'Post lesen' };
  const made = await runAsOrbi(request, [appCall(`bots/${ctx.bot.id}/routines`, { name: 'Post lesen', instruction: 'Lies die neue Mail und schlag eine Antwort vor.', trigger: { kind: 'mail', toolkit: 'gmail' } }), orbiCall('show', { card: line }), 'echo END'].join('\n'));
  expect(made).toMatch(/"name":"Post lesen".* HTTP=201/);
  expect(made.split('\n')[0]).toContain('"nextRunAt":null');
  mailRoutine = { id: /"id":"([^"]+)"/.exec(made)[1] };
  // A new trigger is due at once; poll it now (the inbox is empty) so only this spec takes the next mail.
  await pollMail(request, mailRoutine.id);
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(page.locator('.chat-system', { hasText: 'Routine erstellt' }).last()).toContainText('Post lesen');
  await openRoutines(page);
  const row = page.locator('#rtAll .rt-row', { hasText: 'Post lesen' }).first();
  await expect(row).toContainText('Bei neuer Mail · test-gmail@example.com');
  await row.locator('.rt-row-text').click();
  await expect(row.getByRole('button', { name: 'Löschen' })).toBeVisible();
  await both(page, 'accept-mail-routine', page.locator('#rtAll'));
});

// ---------------------------------------------------------------- 2. mail-neu
test('2 mail-neu: a new mail gives a line and a draft, Senden sends the reply in the thread; the same mail twice is one run @step7', async ({ page, request }) => {
  mailFlow();
  await fresh(request);
  await fake('/__inbox', { id: 'm_anna', from: 'Anna <anna@example.com>', subject: 'Rechnung 12', body: 'Bitte um Zahlung bis Montag.', threadId: 'thread_77', date: new Date(Date.now() + 5000).toISOString() });
  rmSync(join(home(), 'mail-event-id'), { force: true });
  nextRun([
    waitForFile('mail-event-id'),
    orbiCall('draft', { channel: 'email', recipients: [], body: 'Danke, ich zahle morgen.', replyTo: '__ID__' }).replace('"__ID__"', `'"$(cat "$HOME/mail-event-id")"'`),
    'echo END',
  ].join('\n'));
  expect(await pollMail(request, mailRoutine.id)).toMatchObject({ seen: 1, started: 1 });
  // Error case: the same mail again starts no second run; it is not new, so it is not counted as seen (docs/api.md).
  const again = await pollMail(request, mailRoutine.id);
  expect(again).toMatchObject({ seen: 0, started: 0 });
  expect(again.skipped).toEqual({});
  const [event] = (await (await request.get(`/api/routines/${mailRoutine.id}/mail-events`)).json()).events;
  writeFileSync(join(home(), 'mail-event-id'), String(event.id));
  await runEnded();
  endRun();
  rmSync(join(home(), 'mail-event-id'), { force: true });
  await idle(request);
  expect(await (await request.get(`/api/routines/${mailRoutine.id}/runs`)).json()).toHaveLength(1);
  await openChat(page);
  await expect(page.getByText('anna@example.com · Rechnung 12').last()).toBeVisible();
  const draft = page.locator('.chat-card.draft').last();
  await expect(draft.locator('.chat-reply-quote')).toContainText('Bitte um Zahlung bis Montag.');
  await both(page, 'accept-mail-neu');
  expect((await fake('/__sent')).replied).toEqual([]); // nothing is sent before Senden
  await draft.locator('[data-draft="send"]').click();
  await expect(async () => {
    const { replied } = await fake('/__sent');
    expect(replied).toHaveLength(1);
    expect(replied[0]).toMatchObject({ slug: 'GMAIL_REPLY_TO_THREAD', threadId: 'thread_77', body: 'Danke, ich zahle morgen.', to: 'anna@example.com' });
  }).toPass({ timeout: 15000 });
  // Error case: a mailbox whose key the server rejects gives the connect card, once.
  const cards = async () => (await cardsOf(request, 'connect')).length;
  const before = await cards();
  await fake('/__mode', { mode: 'auth_error' });
  expect((await pollMail(request, mailRoutine.id)).status).toBe('error_auth');
  expect((await pollMail(request, mailRoutine.id)).status).toBe('error_auth');
  expect(await cards()).toBe(before + 1);
  await fake('/__mode', { mode: 'ok' });
  expect((await pollMail(request, mailRoutine.id)).status).toBe('active');
  await request.delete(`/api/routines/${mailRoutine.id}`);
  mailRoutine = null;
});

// ---------------------------------------------------------------- 3. kaufen
test('3 kaufen: hits, product page, Erlauben, pay with the test card, Fertig, Bestellt; the declined card pays nothing @step7', async ({ page, request }) => {
  needShop();
  test.setTimeout(180000);
  await fresh(request);
  const hits = { type: 'products', items: [
    { name: 'Kaffeebohnen 1 kg', shop: 'Otto', color: '#d6001c', price: '12,90 €', image: `attachment:${image}`, note: 'Ganze Bohne, mittel geröstet.' },
    { name: 'Kaffeebohnen 1 kg', shop: 'Rösterei', color: '#43a561', price: '14,00 €', image: `attachment:${image}` },
  ] };
  await runAsOrbi(request, [orbiCall('show', { card: hits, text: 'Das habe ich gefunden.' }), 'echo END'].join('\n'));
  await openChat(page);
  await expect(lastBlock(page, 'products').locator('.blk-prod')).toHaveCount(2);
  await lastBlock(page, 'products').locator('.blk-prod__open').first().click();
  await expect(page.locator('.blk-dialog')).toContainText('Kaffeebohnen 1 kg');
  await expect.poll(() => page.evaluate(() => document.getAnimations().filter(a => a.playState === 'running').length)).toBe(0); // not mid-open
  await both(page, 'accept-kaufen-treffer', page.locator('.blk-dialog'));
  await page.keyboard.press('Escape');
  // Error case first (so the paid order is the last block, the parcel of paket): the declined test card 4000 0000 0000 0002 pays nothing.
  const order = await askToBuy(page, request, `accept-decl-${Date.now()}`);
  await payWithCard(page, '4000 0000 0000 0002');
  await expect.poll(() => orderStatus(request, order.id), { timeout: 30000 }).toBe('declined');
  await expect(page.locator('.chat-pay[data-status="declined"]').last()).toContainText('abgelehnt');
  // A new pay card waits; nothing is paid. The test leaves it open and cancels it.
  await expect(payCard(page)).toBeVisible();
  const next = await lastOrder(request);
  expect(next.id).not.toBe(order.id);
  expect((await request.post(`/api/orders/${next.id}/cancel`)).ok()).toBeTruthy();
  await page.reload();
  await expect(page.locator('.blk--order').last()).not.toContainText('Bestellt');
  await both(page, 'accept-kaufen-fehler');
  // The user buys: the pay card with the test card 4242; the server pays the fake shop once.
  const key = `accept-buy-${Date.now()}`;
  paid = await buy(page, request, key, orderBody(key), { shotName: 'accept-kaufen' });
  await expect(page.locator('.blk--order').last()).toContainText('Kaffeeshop');
  await both(page, 'accept-kaufen');
});

// ---------------------------------------------------------------- 4. vergleich
test('4 vergleich: the comparison table, and "Nichts gefunden" as a plain line @step7', async ({ page, request }) => {
  // The chat keeps the paid order of kaufen: paket moves its block next.
  const compare = { type: 'grid', columns: ['Shop', 'Produkt', 'Preis'], rows: [['Otto', 'Kaffeebohnen 1 kg', '12,90 €'], ['Amazon', 'Kaffeebohnen 1 kg', '13,49 €'], ['Rösterei', 'Kaffeebohnen 1 kg', '14,00 €']] };
  await runAsOrbi(request, [orbiCall('show', { card: compare, text: 'Das habe ich verglichen.' }), 'echo END'].join('\n'));
  await openChat(page);
  await expect(lastBlock(page, 'grid').locator('tbody tr')).toHaveCount(3);
  await both(page, 'accept-vergleich');
  // Error case: a bad grid is refused by the server and nothing is drawn.
  const bad = await runAsOrbi(request, [orbiCall('show', { card: { type: 'grid', columns: ['A'], rows: 'kein Array' } }), 'echo END'].join('\n'));
  expect(bad).toMatch(/HTTP=4\d\d/);
  const nothing = { type: 'line', icon: 'info', title: 'Nichts gefunden', text: 'Ich habe in drei Shops gesucht, aber nichts Passendes gefunden.' };
  await runAsOrbi(request, [orbiCall('show', { card: nothing }), 'echo END'].join('\n'));
  await page.reload();
  await expect(page.getByText('Nichts gefunden').last()).toBeVisible();
  expect(await page.locator('.blk--grid').count()).toBe(1);
  await both(page, 'accept-vergleich-fehler');
});

// ---------------------------------------------------------------- 5. paket
test('5 paket: the order block moves in place to unterwegs and zugestellt; a problem is shown and then solved @step7', async ({ page, request }) => {
  needShop();
  test.skip(!paid, 'kaufen did not leave a paid order');
  await openChat(page);
  const orderCards = async () => (await messages(request)).filter(m => m.card?.type === 'order').map(m => m.id);
  const ids = await orderCards();
  let last = await page.locator('.blk--order').last().locator('.blk-order__status').textContent();
  // unterwegs, then a problem (the error case: the parcel did not arrive), then zugestellt.
  const revOf = async () => (await messages(request)).filter(m => m.card?.type === 'order').at(-1)?.card?.rev ?? 0;
  for (const [state, name] of [['shipped', 'unterwegs'], ['problem', 'fehler'], ['delivered', 'zugestellt']]) {
    const revBefore = await revOf();
    expect(await claimOrder(request, paid.order.id, { status: state, ...(state === 'problem' ? { note: 'Zustellung gescheitert' } : {}) })).toMatch(/HTTP=200/);
    await expect.poll(revOf).toBeGreaterThan(revBefore); // the same card moves on: its revision goes up
    await page.reload();
    await expect(page.locator('.blk--order').last()).toBeVisible();
    const now = await page.locator('.blk--order').last().locator('.blk-order__status').textContent();
    expect(now).not.toBe(last);
    last = now;
    await both(page, `accept-paket-${name}`);
  }
  expect((await orderCards()).every(id => ids.includes(id))).toBe(true); // the same cards moved, no new ones
});

// ---------------------------------------------------------------- 6. selbst-kaufen
test('6 selbst-kaufen: Erlauben on the grant card, the routine buys inside the limit, 1 cent over asks again @step7', async ({ page, request }) => {
  needShop();
  test.setTimeout(240000);
  await fresh(request);
  expect((await request.post(`${SHOP}/__reset`)).ok()).toBeTruthy();
  const made = await request.post(`/api/bots/${ctx.bot.id}/routines`, { data: { name: 'Kaffee nachbestellen', instruction: 'Bestell Kaffeebohnen nach.', cron: '0 8 1 1 *' } });
  expect(made.ok()).toBeTruthy();
  const routineId = (await made.json()).id;
  const orders = async () => (await (await request.get(`/api/bots/${ctx.bot.id}/orders`)).json());
  const shopOrders = async () => (await (await request.get(`${SHOP}/__orders`)).json()).orders;
  const orderCall = body => [orbiCall('orders', body), 'echo END'].join('\n');
  const grant = { routineId, perOrderCents: 1500, perMonthCents: 4500, origin: SHOP, what: 'Kaffeebohnen', days: 30, payment: 'Testkarte', address: 'Zuhause' };
  expect(await runAsOrbi(request, [orbiCall('grants', grant), 'echo END'].join('\n'))).toContain('"status":"pending"');
  await openChat(page);
  const card = approvalCard(page);
  await expect(card.locator('.fg-what')).toContainText('höchstens 15,00 € pro Kauf');
  await expect(card.getByRole('button', { name: 'Immer erlauben' })).toHaveCount(0);
  await both(page, 'accept-selbst-kaufen-fragen');
  await card.getByRole('button', { name: 'Erlauben', exact: true }).click();
  await expect.poll(async () => (await (await request.get(`/api/routines/${routineId}/grant`)).json()).grant?.state).toBe('active');
  await settle(request);
  // The loopback fixture accepts a blank security code: the routine pays by itself inside the limit.
  const first = await runAsRoutine(request, routineId, orderCall(orderBody(`accept-self-${Date.now()}`)));
  expect(first).toMatch(/"status":"(paying|approved|paid)"/);
  await expect.poll(async () => (await shopOrders()).length, { timeout: 60000 }).toBe(1);
  await page.reload();
  await expect(page.locator('.blk--order').last()).toBeVisible();
  await both(page, 'accept-selbst-kaufen');
  // Error case: one cent over the limit per order gives the normal card, and the click on Ablehnen pays nothing.
  const over = await runAsRoutine(request, routineId, orderCall(orderBody(`accept-over-${Date.now()}`, { items: [{ name: 'Kaffeebohnen 5 kg', qty: 1, unitCents: 1501 }], totalCents: 1501 })));
  expect(over).toContain('"status":"pending"');
  const overOrder = (await orders())[0];
  await page.reload();
  await expect(payCard(page)).toContainText('15,01');
  await both(page, 'accept-selbst-kaufen-fehler');
  await refuse(page, request, overOrder);
  expect(await shopOrders()).toHaveLength(1);
  await request.delete(`/api/routines/${routineId}/grant`);
  await request.delete(`/api/routines/${routineId}`);
});

// ---------------------------------------------------------------- 7. flug
test('7 flug: hits, details, Rückflug, Buchen shows the tickets and sends the request, booking is an order the user pays; "approve geld" is refused @step7', async ({ page, request }) => {
  needShop();
  test.setTimeout(180000);
  const violations = noViolations(page);
  await fresh(request);
  await runAsOrbi(request, [orbiCall('show', { card: flights(), text: 'Der TAP-Flug um 12:50 ist mein Tipp: direkt und günstig.' }), 'echo END'].join('\n'));
  await openChat(page);
  const card = lastBlock(page, 'flights');
  await expect(card.locator('.blk-flight')).toHaveCount(2);
  await expect(card.locator('.is-picked')).toContainText('MUC');
  await card.getByRole('button', { name: 'Weiter', exact: true }).click();
  await expect(card).toContainText('Lissabon → München');
  await both(page, 'accept-flug');
  await card.locator('[data-book]').click();
  const ask = page.locator('.modal:not([inert]) .blk-ask');
  await expect(ask).toContainText(/TP 553.*TP 554.*262\s*€/s);
  expect((await messages(request)).filter(m => m.role === 'user' && /TP 553/.test(m.text))).toHaveLength(0);
  await ask.getByRole('button', { name: 'Buchen' }).click();
  await expect.poll(async () => (await messages(request)).filter(m => m.role === 'user' && /TP 553.*TP 554.*262\s*€/s.test(m.text)).length).toBe(1);
  await idle(request);
  // Error case: money never goes through a plain approval.
  const refused = await runAsOrbi(request, [orbiCall('approve', { reason: 'geld', text: 'Bucht TP 553 und TP 554 für 262 €.' }), 'echo END'].join('\n'));
  expect(refused).toMatch(/use_order.* HTTP=409/);
  expect(await page.locator('.approval-card[data-message-id]').count()).toBe(0);
  await both(page, 'accept-flug-fehler');
  // The booking is an order: the pay card, then (the server cannot fill an airline's checkout) the live screen, Fertig.
  const key = `accept-flug-${Date.now()}`;
  await buyOnScreen(page, request, key, orderBody(key, { shop: 'TAP Air Portugal', items: [{ name: 'Flug TP 553 und TP 554', qty: 1, unitCents: 26200 }], totalCents: 26200 }));
  await expect(page.locator('.blk--order').last()).toContainText('TAP Air Portugal');
  await both(page, 'accept-flug-gebucht');
  expect(violations).toEqual([]);
});

// ---------------------------------------------------------------- 8. hotel
test('8 hotel: the map, the page of a hotel, Buchen shows the stay; the booking card can be refused @step7', async ({ page, request }) => {
  needShop();
  test.setTimeout(180000);
  const violations = noViolations(page);
  await fresh(request);
  await runAsOrbi(request, [orbiCall('show', { card: hotels(image), text: 'Casa Alfama ist mein Tipp: Frühstück dabei, gratis stornierbar.' }), 'echo END'].join('\n'));
  await openChat(page);
  const card = lastBlock(page, 'hotels');
  await expect(card.locator('.mv-pin')).toHaveCount(3);
  await expect.poll(() => card.locator('.mv-img').evaluate(i => i.complete && i.naturalWidth > 0)).toBe(true);
  await both(page, 'accept-hotel-karte');
  await card.locator('.mv-card', { hasText: 'Casa Alfama' }).click();
  const dialog = page.locator('.modal:not([inert]) .blk-dialog');
  await expect(dialog).toContainText('378 €');
  await both(page, 'accept-hotel', dialog);
  await dialog.getByRole('button', { name: 'Buchen' }).click();
  await expect(page.locator('.modal:not([inert]) .blk-ask')).toContainText(/Casa Alfama.*378 €/s);
  await page.keyboard.press('Escape');
  // Error case: the user refuses the booking card; nothing is paid.
  const key = `accept-hotel-${Date.now()}`;
  const order = await askToBuy(page, request, key, orderBody(key, { shop: 'Casa Alfama', items: [{ name: 'Casa Alfama, 7 Nächte', qty: 1, unitCents: 37800 }], totalCents: 37800 }));
  await expect(payCard(page)).toContainText('378');
  await both(page, 'accept-hotel-fehler');
  await refuse(page, request, order);
  expect(await page.locator('.chat-handoff').count()).toBe(0);
  expect(violations).toEqual([]);
});

// ---------------------------------------------------------------- 9. zug
test('9 zug: one message and no card; the user leaves the pay screen with "Gerade nicht" and nothing is paid @step7', async ({ page, request }) => {
  needShop();
  test.setTimeout(180000);
  await fresh(request);
  await openChat(page);
  const text = 'Beste Verbindung: ICE 595, München Hbf 08:14 → Hamburg Hbf 14:02, ein Umstieg in Hannover, Sparpreis 49,90 €. Ohne Stornomöglichkeit.';
  await runAsOrbi(request, [orbiCall('say', { text }), 'echo END'].join('\n'));
  await expect(page.locator('#chatColumn')).toContainText('ICE 595');
  expect(await page.locator('.blk').count()).toBe(0); // no card for a train
  await both(page, 'accept-zug');
  const key = `accept-zug-${Date.now()}`;
  const order = await askToBuy(page, request, key, orderBody(key, { checkoutUrl: SCREEN_CHECKOUT(), shop: 'Deutsche Bahn', items: [{ name: 'ICE 595 München Hbf nach Hamburg Hbf', qty: 1, unitCents: 4990 }], totalCents: 4990 }));
  const handoff = await allowAndHandoff(page, request, order);
  // Error case: "Gerade nicht" on the pay screen card.
  await handoff.getByRole('button', { name: 'Gerade nicht' }).click();
  await expect.poll(() => orderStatus(request, order.id)).not.toBe('paying');
  expect(['cancelled', 'unknown', 'expired']).toContain(await orderStatus(request, order.id));
  await idle(request);
  await both(page, 'accept-zug-fehler');
});

// ---------------------------------------------------------------- 10. wetter
test('10 wetter: the weather block shows now, hourly and daily; an unknown place and an empty one are refused @step7', async ({ page, request }) => {
  test.skip(!LOCAL, 'the fake services run next to a local server only');
  await fresh(request);
  await request.post(`${FAKE_TRAVEL}/__reset`);
  const tag = Date.now().toString(36); // the server keeps an answer 15 minutes per place text
  const get = place => orbiGet(`weather?place=${encodeURIComponent(place)}&days=4`);
  const out = await runAsOrbi(request, [get(`München ${tag}`), get('Nirgendwoxyz'), orbiGet('weather?place=&days=3'), 'echo END'].join('\n'));
  const lines = out.split('\n');
  expect(lines[0]).toMatch(/"city":"München".* HTTP=200/);
  expect(lines[1]).toMatch(/"code":"place_not_found".* HTTP=404/); // error cases
  expect(lines[2]).toMatch(/"code":"query_invalid".* HTTP=400/);
  const weather = JSON.parse(lines[0].replace(/ HTTP=\d+$/, ''));
  await runAsOrbi(request, [orbiCall('show', { card: weather, text: 'In München bleibt es kalt. Mit Schnee am Donnerstag.' }), 'echo END'].join('\n'));
  await openChat(page);
  await expect(lastBlock(page, 'weather')).toContainText('München');
  await expect(lastBlock(page, 'weather').locator('.blk-wx__days li')).toHaveCount(4);
  await both(page, 'accept-wetter');
  await page.locator('#chatInput').fill('');
  // A last `say` is held for the turn's own answer, so the Orbi's words come with a line card.
  const unknown = { type: 'line', icon: 'info', title: 'Ort nicht gefunden', text: 'Nirgendwoxyz kenne ich nicht.' };
  await runAsOrbi(request, [orbiCall('show', { card: unknown, text: 'Den Ort „Nirgendwoxyz“ kenne ich nicht. Welche Stadt meinst du?' }), 'echo END'].join('\n'));
  await expect(page.locator('#chatColumn')).toContainText('Nirgendwoxyz');
  await both(page, 'accept-wetter-fehler');
});

// ---------------------------------------------------------------- 11. orte
test('11 orte: map with photo cards, details, Tisch fills the box; an empty search is refused @step7', async ({ page, request }) => {
  const violations = noViolations(page);
  await fresh(request);
  await runAsOrbi(request, [orbiCall('show', { card: places(image), text: 'Zwei Tipps in der Alfama. Die Taberna hat noch bis 23:00 offen.' }), 'echo END'].join('\n'));
  await openChat(page);
  const card = lastBlock(page, 'places');
  await expect(card.locator('.mv-card')).toHaveCount(2);
  await expect.poll(() => card.locator('.mv-img').evaluate(i => i.complete && i.naturalWidth > 0)).toBe(true);
  await both(page, 'accept-orte-karte');
  await card.locator('.mv-card').first().click();
  const dialog = page.locator('.modal:not([inert]) .blk-dialog');
  await expect(dialog).toContainText('Calçada do Forte 22');
  await both(page, 'accept-orte', dialog);
  await expect(dialog.getByRole('button', { name: 'In Karten öffnen' })).toBeVisible(); // what it opens: step7-travel
  await dialog.getByRole('button', { name: 'Tisch reservieren' }).click();
  await expect(page.locator('.modal:not([inert]) .blk-ask')).toContainText('Taberna Sal Grosso');
  await page.keyboard.press('Escape');
  expect((await messages(request)).filter(m => m.role === 'user' && /Bitte reservier/.test(m.text))).toHaveLength(0);
  // Error case: an empty search is refused before any service is asked.
  const empty = await runAsOrbi(request, [orbiGet('place?q='), 'echo END'].join('\n'));
  expect(empty).toMatch(/"code":"query_invalid".* HTTP=400/);
  await both(page, 'accept-orte-fehler');
  expect(violations).toEqual([]);
});

// ---------------------------------------------------------------- 12. tisch
test('12 tisch: the table block, Tisch anfragen sends the request, then the line "Im Kalender"; no free table is said plainly @step7', async ({ page, request }) => {
  await fresh(request);
  const table = { type: 'table', place: 'Taberna Sal Grosso', people: 2, when: 'Mi., 9. Dez. · 19:00', hint: 'z. B. Fensterplatz' };
  await runAsOrbi(request, [orbiCall('show', { card: table, text: 'Ich habe 19:00 Uhr für zwei Personen vorbereitet.' }), orbiCall('question', { title: 'Soll es drinnen oder draußen sein?', options: ['Drinnen', 'Draußen'] }), 'echo END'].join('\n'));
  await openChat(page);
  await expect(lastBlock(page, 'table')).toContainText('Taberna Sal Grosso');
  await expect(page.locator('#chatColumn').getByText('Soll es drinnen oder draußen sein?')).toBeVisible(); // the last message of the run is drawn: the chat has stopped redrawing
  await both(page, 'accept-tisch');
  await lastBlock(page, 'table').locator('.blk-note__in').fill('Fensterplatz');
  await lastBlock(page, 'table').getByRole('button', { name: 'Tisch anfragen' }).click();
  await expect.poll(async () => (await messages(request)).filter(m => m.role === 'user' && m.text === 'Reservier einen Tisch für 2 im Taberna Sal Grosso, Mi., 9. Dez. · 19:00. Wunsch: Fensterplatz').length).toBe(1);
  await idle(request);
  const line = { type: 'line', icon: 'calendar', title: 'Im Kalender', text: 'Taberna Sal Grosso · Mi., 19:00 · 2 Personen' };
  const out = await runAsOrbi(request, [orbiCall('show', { card: line }), orbiCall('say', { text: 'Reserviert: Taberna Sal Grosso, Mittwoch 19:00, zwei Personen, Fensterplatz.', final: true }), 'echo END'].join('\n'));
  expect(out.match(/HTTP=200/g)).toHaveLength(2);
  await expect(page.locator('.chat-system', { hasText: 'Im Kalender' }).last()).toContainText('19:00');
  // Error case: no table free.
  const none = { type: 'line', icon: 'info', title: 'Kein Tisch frei', text: 'Taberna Sal Grosso · Mi., 19:00 ist ausgebucht.' };
  await runAsOrbi(request, [orbiCall('show', { card: none }), 'echo END'].join('\n'));
  await expect(page.getByText('Kein Tisch frei').last()).toBeVisible();
  await both(page, 'accept-tisch-fehler');
});

// A message that arrives while the note is typed redraws the chat: the note keeps its text and its focus (flaky '12 tisch' root cause).
test('12b tisch: a redraw of the chat in the middle of typing keeps the note text and the focus @step7', async ({ page, request }) => {
  await fresh(request);
  const table = { type: 'table', place: 'Taberna Sal Grosso', people: 2, when: 'Mi., 9. Dez. · 19:00', hint: 'z. B. Fensterplatz' };
  await runAsOrbi(request, [orbiCall('show', { card: table, text: 'Ich habe 19:00 Uhr für zwei Personen vorbereitet.' }), 'echo END'].join('\n'));
  await openChat(page);
  const note = lastBlock(page, 'table').locator('.blk-note__in');
  await note.click();
  await page.keyboard.type('Fenster');
  await runAsOrbi(request, [orbiCall('say', { text: 'Noch eine Nachricht.', final: true }), 'echo END'].join('\n'));
  await expect(page.locator('#chatColumn').getByText('Noch eine Nachricht.')).toBeVisible();
  await page.keyboard.type('platz');
  await expect(lastBlock(page, 'table').locator('.blk-note__in')).toHaveValue('Fensterplatz');
  await expect(lastBlock(page, 'table').locator('.blk-note__in')).toBeFocused();
});

// ---------------------------------------------------------------- 13. kalender
test('13 kalender: the first read shows the day without a card; an "Erst fragen" rule asks, Erlauben shows the day, Ablehnen reads nothing, Immer erlauben stops asking @step7', async ({ page, request }) => {
  const askRule = () => request.post('/api/approval-rules', { data: { reason: 'kalender', mode: 'ask' } });
  // No rule: reading the calendar needs no card (2026-12-16).
  await dropCalendarRules(request);
  await fresh(request);
  await openChat(page);
  const first = await runAsOrbi(request, [askCalendar, orbiCall('show', { card: calendarCard(), text: 'Morgen ist früh Klausur, dann Elternsprechtag. Ab 15:30 bist du frei.' }), 'echo END'].join('\n'));
  expect(first).toMatch(/"status":"allowed".* HTTP=200/);
  await expect(lastBlock(page, 'calendar').locator('.blk-event')).toHaveCount(3);
  expect(await page.locator('.approval-card[data-message-id]').count()).toBe(0);
  await both(page, 'accept-kalender');
  // "Erst fragen" forces a card: Erlauben shows the day.
  await dropCalendarRules(request);
  expect((await askRule()).status()).toBe(201);
  await fresh(request);
  await openChat(page);
  let run = runAsOrbi(request, [askCalendar, orbiCall('show', { card: calendarCard(), text: 'Morgen ist früh Klausur, dann Elternsprechtag. Ab 15:30 bist du frei.' }), 'echo END'].join('\n'));
  let ask = page.locator('.approval-card[data-message-id]').last();
  await expect(ask).toContainText('Kalender', { timeout: 20000 });
  await expect(ask.locator('[data-approval="always"]')).toBeVisible();
  await ask.locator('[data-approval="allow"]').click();
  expect(await run).toMatch(/"status":"allowed".* HTTP=200/);
  await expect(lastBlock(page, 'calendar').locator('.blk-event')).toHaveCount(3);
  await both(page, 'accept-kalender-fragen');
  // Error case: Ablehnen.
  await fresh(request);
  await openChat(page);
  run = runAsOrbi(request, [askCalendar, orbiCall('say', { text: 'Ich habe deinen Kalender nicht gelesen. Nenn mir die Termine gern selbst.', final: true }), 'echo END'].join('\n'));
  ask = page.locator('.approval-card[data-message-id]').last();
  await expect(ask.locator('[data-approval="deny"]')).toBeVisible({ timeout: 20000 });
  await ask.locator('[data-approval="deny"]').click();
  expect(await run).toMatch(/"status":"denied".* HTTP=200/);
  await expect(page.locator('#chatColumn')).toContainText('nicht gelesen');
  expect(await page.locator('.blk--calendar').count()).toBe(0);
  await both(page, 'accept-kalender-fehler');
  // Immer erlauben: the next read needs no card.
  run = runAsOrbi(request, [askCalendar, 'echo END'].join('\n'));
  const always = page.locator('.approval-card[data-message-id]').last().locator('[data-approval="always"]');
  await expect(always).toBeVisible({ timeout: 20000 });
  await always.click();
  expect(await run).toMatch(/"status":"allowed".* HTTP=200/);
  // The latest choice wins: the newer "Immer erlauben" lifts the "Erst fragen" rule, none is deleted by hand.
  expect((await (await request.get('/api/approval-rules')).json()).some(rule => rule.reason === 'kalender' && rule.mode === 'allow')).toBe(true);
  expect(await runAsOrbi(request, [askCalendar, 'echo END'].join('\n'))).toMatch(/"status":"allowed".* HTTP=200/);
  await dropCalendarRules(request);
});

// ---------------------------------------------------------------- 14. vormachen
test('14 vormachen: the user shows a task and clicks Fertig, the skill is learned; "Gerade nicht" drops it @step7', async ({ page, request }) => {
  test.setTimeout(150000);
  const fixture = join(data(), 'teach-fixture');
  await fresh(request);
  writeFileSync(fixture, ''); // teaching without a docker screen (ORBITBOT_TEST_MODE)
  try {
    const start = await request.post(`/api/bots/${ctx.bot.id}/teach`, { data: { on: true, task: 'Stadtwerke-Rechnung holen' } });
    expect(start.ok(), await start.text()).toBeTruthy();
    const { recording } = await start.json();
    await openChat(page);
    const handoff = page.locator('.chat-handoff').last();
    await expect(handoff).toContainText('Zeig mir die Aufgabe einmal');
    await expect(handoff.getByRole('button', { name: 'Bildschirm öffnen' })).toBeVisible();
    await both(page, 'accept-vormachen');
    const draft = { name: 'stadtwerke-rechnung', description: 'Holt die aktuelle Rechnung bei den Stadtwerken.', inputs: ['monat'], recording,
      steps: [{ intent: 'Anmelden', hint: 'botctl browser login stadtwerke --url https://stadtwerke.example', check: 'Die Adresse enthält /konto' }] };
    nextRun([orbiCall('skills/draft', draft), 'echo END'].join('\n'));
    await handoff.getByRole('button', { name: 'Erledigt' }).click();
    await runEnded();
    endRun();
    expect(await cardsOf(request, 'line').then(list => list.some(m => m.card.title === 'Fähigkeit gelernt'))).toBe(true);
    await idle(request);
    await expect(page.getByText('Fähigkeit gelernt').last()).toBeVisible();
    await both(page, 'accept-vormachen-gelernt');
    await request.delete('/api/skills/stadtwerke-rechnung');
    // Error case: the user changes their mind and the lesson ends without a skill.
    const again = await request.post(`/api/bots/${ctx.bot.id}/teach`, { data: { on: true, task: 'Abbrechen' } });
    const folder = join(data(), 'data', 'recordings', ctx.bot.id, (await again.json()).recording);
    await expect(page.locator('.chat-handoff').last().getByRole('button', { name: 'Gerade nicht' })).toBeVisible();
    await both(page, 'accept-vormachen-fehler');
    await page.locator('.chat-handoff').last().getByRole('button', { name: 'Gerade nicht' }).click();
    await expect.poll(() => existsSync(folder)).toBeFalsy();
    expect((await request.get('/api/skills/abbrechen')).ok()).toBe(false);
  } finally {
    rmSync(fixture, { force: true });
    await request.post(`/api/bots/${ctx.bot.id}/pause`, { data: { paused: false } });
  }
});

// ---------------------------------------------------------------- 15. onepassword
test('15 onepassword: connect card and form, the user saves the key, a missing op is said; the login card has no "Immer erlauben" @step7', async ({ page, request }) => {
  test.setTimeout(120000);
  const fixture = join(data(), 'op-fixture.json');
  rmSync(fixture, { force: true });
  await fresh(request);
  await request.delete('/api/onepassword');
  expect((await (await request.get('/api/onepassword')).json()).state).toBe('no_token');
  expect(await runAsOrbi(request, [orbiCall('onepassword/connect', {}), 'echo END'].join('\n'))).toMatch(/"shown":true.* HTTP=200/);
  await openChat(page);
  await expect(page.getByText('1Password verbinden').last()).toBeVisible();
  const form = page.locator('.chat-secure').last();
  await expect(form).toContainText('Schlüssel des 1Password-Service-Kontos');
  await both(page, 'accept-onepassword');
  await form.locator('[data-secure-open]').click();
  await page.locator('.chat-secure-dialog [data-secret]').fill('ops_e2e_token_1234');
  await page.locator('.chat-secure-dialog [data-secure-save]').click();
  // Error case: there is no `op` on this server; the chat says so and the connect card stays open.
  await expect(page.getByText('Programm 1Password fehlt auf dem Server').last()).toBeVisible();
  expect((await (await request.get('/api/onepassword')).json()).state).toBe('no_program');
  await both(page, 'accept-onepassword-fehler');
  // With `op` (the fixture) the login asks every time, and "Immer erlauben" does not exist for it.
  writeFileSync(fixture, JSON.stringify({ items: [{ title: 'otto.de', vault: 'OrbitBot', urls: ['https://www.otto.de'], username: 'ich@example.org', password: 'geheim-pass-99' }] }));
  // In "Auto" the login on its own website goes through, so this looks at "ask first".
  await request.put('/api/settings', { data: { approvalMode: 'ask' } });
  const rule = await (await request.post('/api/approval-rules', { data: { reason: 'geheimnis', mode: 'allow' } })).json();
  try {
    const run = runAsOrbi(request, [orbiCall('secrets/browser-login', { name: 'otto.de', url: 'https://www.otto.de/login' }), 'echo END'].join('\n'));
    const card = page.locator('.chat-approval').last();
    await expect(card).toContainText('Meldet sich bei www.otto.de mit deinem Login aus 1Password an.', { timeout: 20000 });
    await expect(card.getByRole('button', { name: 'Immer erlauben' })).toHaveCount(0);
    await both(page, 'accept-onepassword-login');
    await card.getByRole('button', { name: 'Ablehnen' }).click();
    const out = await run;
    expect(out).toContain('"status":"denied"');
    expect(out).not.toContain('geheim-pass-99');
  } finally {
    await request.put('/api/settings', { data: { approvalMode: 'auto' } });
    await request.delete(`/api/approval-rules/${rule.id}`);
    await request.delete('/api/onepassword');
    rmSync(fixture, { force: true });
  }
});

// ---------------------------------------------------------------- 16. gedaechtnis
memoryTest('16 gedaechtnis: the sentence to copy, pasting four lines adds three; a too long line is refused @step7', async ({ page, request }) => {
  await fresh(request);
  const tag = Date.now().toString(36); // the lines are new on every run, also on a server that kept its USER.md
  const known = `Lehrer in Berlin ${tag}`;
  const prompt = (await (await request.get('/api/memory/import/prompt')).json()).prompt;
  expect(prompt).toContain('Schreib alles auf, was du über mich weißt');
  expect(await (await request.post('/api/memory/import', { data: { text: `- ${known}` } })).json()).toEqual({ added: 1, known: 0 });
  // A last `say` is held for the turn's own answer; a card after it lets the sentence through.
  const start = { type: 'line', icon: 'bookmark', title: 'Gedächtnis', text: 'Satz zum Kopieren' };
  await runAsOrbi(request, [orbiCall('say', { text: `Schick ChatGPT diesen Satz und füg die Antwort hier ein:\n\n\`\`\`\n${prompt}\n\`\`\`` }), orbiCall('show', { card: start }), 'echo END'].join('\n'));
  await openChat(page);
  await expect(page.locator('#chatColumn')).toContainText('Schreib alles auf');
  await both(page, 'accept-gedaechtnis-start');
  const pasted = `- ${known}\n- Trinkt Kaffee schwarz ${tag}\n- Fliegt lieber früh ${tag}\n- Plant im Januar Lissabon ${tag}`;
  expect(await runAsOrbi(request, [orbiCall('memory/import', { text: pasted }), 'echo END'].join('\n'))).toMatch(/"added":3.*"known":1.* HTTP=200/);
  await expect(page.getByText('3 neue Einträge').last()).toBeVisible();
  await both(page, 'accept-gedaechtnis');
  // Error case: a line over 300 characters is refused and nothing is written.
  const tooLong = await request.post('/api/memory/import', { data: { text: `- ${'a'.repeat(301)}` } });
  expect(tooLong.status()).toBe(400);
  expect((await tooLong.json()).code).toBe('import_too_long');
});

// ---------------------------------------------------------------- watch (C3)
test('17 watch: a price watch fires one turn when the price falls; it stays quiet while the price is high @step7', async ({ page, request }) => {
  needShop();
  test.skip(!process.env.SHOP_FAST_TICKS, 'needs orbitbotd with SHOP_TICK_SECONDS=1 and SHOP_WATCH_INTERVAL_SECONDS=1');
  test.setTimeout(120000);
  await fresh(request);
  expect((await request.post(`${SHOP}/__reset`)).ok()).toBeTruthy();
  const name = `Kaffee unter 10 Euro ${Date.now()}`;
  const turns = async () => (await messages(request)).filter(m => m.role === 'routine' && m.text.includes(name)).length;
  expect(await runAsOrbi(request, [orbiCall('watches', { url: `${SHOP}/p/p1`, belowCents: 1000, name }), 'echo END'].join('\n'))).toContain('"ok":true');
  const mine = (await (await request.get(`/api/bots/${ctx.bot.id}/watches`)).json()).find(w => w.url.endsWith('/p/p1'));
  expect(mine).toBeTruthy();
  await expect.poll(async () => (await (await request.get(`/api/bots/${ctx.bot.id}/watches`)).json()).find(w => w.routineId === mine.routineId).checkedAt, { timeout: 20000 }).toBeTruthy();
  expect(await turns()).toBe(0);
  await request.post(`${SHOP}/__price`, { data: { id: 'p1', price: 9.5 } });
  await expect.poll(turns, { timeout: 30000 }).toBe(1);
  await page.waitForTimeout(5000);
  expect(await turns()).toBe(1); // exactly one turn while the price stays low
  await openChat(page);
  await expect(page.getByText('Treffer').last()).toBeVisible();
  await both(page, 'accept-watch');
  await request.delete(`/api/watches/${mine.routineId}`);
  expect((await request.post(`${SHOP}/__reset`)).ok()).toBeTruthy();
  await idle(request);
});

// ---------------------------------------------------------------- gift (C4)
test('18 gift: a gift that arrives too late is refused; the approval card names Oma and the card text; Ablehnen ends it @step7', async ({ page, request }) => {
  needShop();
  await fresh(request);
  await openChat(page);
  const body = orderBody(`accept-gift-${Date.now()}`, { gift: { recipient: 'Oma', message: 'Alles Gute zum Geburtstag', wrap: true, deliverBy: '2026-12-20' }, expectedDelivery: '2026-12-28' });
  // Error case first: too late, nothing to approve.
  expect(await createOrder(request, body)).toMatch(/"code":"gift_late".* HTTP=409/);
  expect(await page.locator('.chat-pay').count()).toBe(0);
  await both(page, 'accept-gift-fehler');
  expect(await createOrder(request, { ...body, idemKey: `${body.idemKey}-ok`, expectedDelivery: '2026-12-18' })).toContain('"status":"pending"');
  const order = await lastOrder(request);
  await expect(payCard(page)).toBeVisible();
  await expect(payCard(page)).toContainText('Oma');
  await expect(payCard(page)).toContainText('Alles Gute zum Geburtstag');
  await both(page, 'accept-gift');
  await refuse(page, request, order);
});

// ---------------------------------------------------------------- map (D11)
test('19 map: the server\'s picture, pins, OSM credit; a view outside the map is refused @step7', async ({ page, request }) => {
  const violations = noViolations(page);
  await fresh(request);
  const map = { type: 'map', title: 'Alfama', items: [{ name: 'Antú Alfama', lat: 38.7109, lon: -9.1289, note: 'Essen' }, { name: 'Taberna Sal Grosso', lat: 38.7118, lon: -9.1303 }, { name: 'Casa Alfama', lat: 38.7121, lon: -9.1303, note: 'Hotel' }] };
  expect(await runAsOrbi(request, [orbiCall('show', { card: map, text: 'Drei Orte in der Alfama, alle zu Fuß erreichbar.' }), 'echo END'].join('\n'))).toMatch(/"shown":true.* HTTP=200/);
  await openChat(page);
  const card = lastBlock(page, 'map');
  await expect(card.locator('.mv-pin')).toHaveCount(3);
  await expect.poll(() => card.locator('.mv-img').evaluate(i => i.complete && i.naturalWidth > 0)).toBe(true);
  await expect(card.locator('.mv-credit')).toContainText('© OpenStreetMap');
  await both(page, 'accept-map', card);
  // Error case: a view outside the map is refused.
  const bad = await request.get('/api/map?lat=91&lon=0&z=5&w=560&h=360');
  expect(bad.status()).toBe(400);
  expect((await bad.json()).code).toBe('map_out_of_range');
  expect(violations).toEqual([]);
});
