import { expect, test } from '@playwright/test';
import { botctlCall, orbiCall, runAsOrbi } from './helpers/orbi.js';
import { shot } from './helpers/shots.js';

// Step 8, the pay card (ADR 31): a purchase shows one server-built pay card; typing the card and pressing "bezahlen" is the
// approval. The server fills the loopback fake shop itself (test stand-in of the pay run), once. 4242 4242 4242 4242 is
// accepted, 4000 0000 0000 0002 is declined and gives a new pay card. Only the published test cards are used.
// Needs the fake shop (tests/web/fixtures/fake-shop.mjs) on SHOP_ORIGIN and orbitbotd with SHOP_TEST_ORIGIN=<the same origin>.
const SHOP = process.env.SHOP_ORIGIN;
test.skip(!SHOP, 'SHOP_ORIGIN (the fake shop) is not set');
test.describe.configure({ mode: 'serial' });

let bot;
const ADDRESS = { name: 'Zuhause', kind: 'address', values: { name: 'Test User', street: 'Teststraße 1', zip: '10115', city: 'Berlin', country: 'DE' } };
const messages = async request => (await (await request.get(`/api/bots/${bot.id}/messages`)).json());
const lastOrder = async request => (await (await request.get(`/api/bots/${bot.id}/orders`)).json())[0];
const status = async (request, id) => (await (await request.get(`/api/orders/${id}`)).json()).status;
const shopOrders = async request => (await (await request.get(`${SHOP}/__orders`)).json()).orders;
const orderBody = key => ({ checkoutUrl: `${SHOP}/checkout?p=p1`, shop: 'Kaffeeshop', items: [{ name: 'Kaffeebohnen 1 kg', qty: 1 }], totalCents: 1290, currency: 'EUR', idemKey: key });
const idle = request => expect.poll(async () => (await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).working, { timeout: 30000 }).toBeFalsy();

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  [bot] = await (await request.get('/api/bots')).json();
  await request.post(`/api/bots/${bot.id}/pause`, { data: { paused: false } });
  await request.post(`${SHOP}/__reset`).catch(() => {});
  if (!(await (await request.get('/api/secrets')).json()).some(e => e.kind === 'address')) {
    expect((await request.post('/api/secrets', { data: ADDRESS })).ok()).toBeTruthy();
  }
});

async function payWith(page, request, key, number) {
  await idle(request);
  const out = await runAsOrbi(request, [orbiCall('orders', orderBody(key)), 'echo END'].join('\n'));
  expect(out).toContain('Bezahlkarte');
  const order = await lastOrder(request);
  // No `order:` approval card any more: the pay card is the one approval.
  expect((await (await request.get('/api/approvals?status=pending')).json()).some(a => a.kind === `order:${order.id}`)).toBe(false);
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const card = page.locator('form.chat-pay[data-status="pending"]').last();
  await expect(card).toBeVisible();
  await expect(card).toContainText('12,90');
  await expect(card).toContainText('Berlin');
  // A kept card is picked already (2026-12-11): the menu's last row opens the fields for a new one.
  if (await card.locator('[data-pay-pick="card"]').count()) {
    await card.locator('[data-pay-pick="card"]').click();
    await card.locator('[data-pay-option="card"][data-value="new"]').click();
  }
  await card.locator('[data-pay="number"]').fill(number);
  await card.locator('[data-pay="expiry"]').fill('12/99');
  await card.locator('[data-pay="cvc"]').fill('123');
  await card.locator('[data-pay="holder"]').fill('Test User');
  return { order, card };
}

test('pay card: 4242 pays once, no card value is kept @step8', async ({ page, request }) => {
  test.setTimeout(120000);
  const { order, card } = await payWith(page, request, `pay-ok-${Date.now()}`, '4242 4242 4242 4242');
  await shot(page, 'bezahlkarte');
  // The form folds into its short form while the payment is on its way, instead of jumping away.
  await page.evaluate(() => {
    window.__folds = [];
    const look = () => {
      const card = document.querySelector('.chat-pay.done.is-settling[data-status="paying"]'), frames = card?.getAnimations().map(move => move.effect.getKeyframes()).find(list => list[0]?.height);
      if (frames) window.__folds.push([parseFloat(frames[0].height), parseFloat(frames.at(-1).height)]);
    };
    new MutationObserver(look).observe(document.querySelector('#chatColumn'), { childList: true, subtree: true, attributes: true, attributeFilter: ['class'] });
  });
  await card.getByRole('button', { name: /bezahlen/ }).click();
  await expect.poll(() => status(request, order.id), { timeout: 30000 }).toBe('paid');
  const folds = await page.evaluate(() => window.__folds);
  if (folds.length) expect(folds[0][0]).toBeGreaterThan(folds[0][1] + 40);
  else expect(await page.evaluate(() => matchMedia('(prefers-reduced-motion: reduce)').matches)).toBe(true);
  const done = page.locator(`.chat-pay[data-status="paid"]`).last();
  await expect(done).toContainText('Bezahlt');
  await expect(done).toContainText('4242');
  await shot(page, 'bezahlkarte-bezahlt');
  const paid = (await shopOrders(request)).filter(o => o.status === 'paid');
  expect(paid).toHaveLength(1);
  // The card number and the CVC are nowhere in the chat.
  const all = JSON.stringify(await messages(request));
  expect(all).not.toContain('4242424242424242');
  expect(all).not.toContain('4242 4242 4242 4242');
  // A second submit for the same order is refused.
  const again = await request.post(`/api/orders/${order.id}/pay`, { data: { totalCents: 1290, card: { number: '4242424242424242', expiry: '12/99', cvc: '123', holder: 'Test User' } } });
  expect(again.status()).toBe(409);
  expect((await shopOrders(request)).filter(o => o.status === 'paid')).toHaveLength(1);
});

test('pay card: one sentence above the cards, and no text under them @step8', async ({ page, request }) => {
  test.setTimeout(120000);
  for (const say of [false, true]) { // with and without an announcement
    await idle(request);
    const body = { ...orderBody(`pay-text-${say}-${Date.now()}`), text: 'Der Kaffee kostet 12,90 €, bezahlen kannst du hier.' };
    const closing = text => botctlCall('say', { text, final: true });
    const out = await runAsOrbi(request, [
      ...(say ? [botctlCall('say', { text: 'Ich leg dir den Kaffee in die Kasse.' })] : []),
      botctlCall('orders', body), closing('Ich hab dir die Bestellung vorbereitet.'), 'echo END'].join('\n'));
    expect(out).toMatch(/pay_card_is_the_answer.* HTTP=409/);
    await idle(request);
    const all = await messages(request), own = all.slice(all.findLastIndex(m => m.role === 'user') + 1).filter(m => m.role === 'bot');
    // The fake program ends its turn with "brain-done": that closing text stays out too.
    expect(own.map(m => [m.text, m.card?.type || m.card?.kind || ''])).toEqual([...(say ? [['Ich leg dir den Kaffee in die Kasse.', '']] : []), [body.text, 'order'], ['', 'payCard']]);
    expect(new Set(own.map(m => m.requestId)).size).toBe(1);
  }
  await page.goto(`/#bot=${bot.id}`);
  const run = page.locator('#chatColumn > .chat-run:has(form.chat-pay[data-status="pending"])').last();
  await expect(run).toHaveAttribute('data-same-request', '');
  // A problem still gets through.
  const out = await runAsOrbi(request, [botctlCall('orders', { ...orderBody(`pay-err-${Date.now()}`), text: 'Der Kaffee.' }), botctlCall('say', { text: 'Achtung, der Shop meldet gerade einen Fehler an der Kasse.', final: true }), 'echo END'].join('\n'));
  expect(out).not.toContain('pay_card_is_the_answer');
  await idle(request);
  expect((await messages(request)).at(-1).text).toContain('meldet gerade einen Fehler');
});

test('pay card: the kept card is picked already and pays with its saved security code @step8', async ({ page, request }) => {
  test.setTimeout(120000);
  await idle(request);
  const out = await runAsOrbi(request, [orbiCall('orders', orderBody(`pay-kept-${Date.now()}`)), 'echo END'].join('\n'));
  expect(out).toContain('Bezahlkarte');
  const order = await lastOrder(request);
  await page.goto(`/#bot=${bot.id}`);
  const card = page.locator('form.chat-pay[data-status="pending"]').last();
  await expect(card.locator('[data-pay-pick="card"]')).toContainText('4242');
  // The code is stored with the card (0.5.15): nothing is typed.
  await expect(card.locator('[data-pay]')).toHaveCount(0);
  const pay = card.getByRole('button', { name: /bezahlen/ });
  await card.locator('[data-pay-pick="card"]').click();
  // The list unfolds inside the card; a second press folds it again (maintainer, 2026-12-11).
  // Open, the row is the list itself: the picked card once, on top, then the others and "Neue Karte".
  const open = card.locator('.chat-pay-group.open');
  await expect(open.locator('[data-pay-option="card"][data-value="new"]')).toHaveText('Neue Karte');
  await expect(open.locator('[data-pay-pick="card"]')).toHaveCount(1); // the picked card once, on top (other saved cards of earlier tests may end in 4242 too)
  await expect(open.locator('[data-pay-pick="card"]')).toContainText('4242');
  await shot(page, 'bezahlkarte-kartenliste');
  await card.locator('[data-pay-pick="card"]').click();
  await expect(open).toHaveCount(0);
  await card.locator('[data-pay-pick="card"]').click();
  await page.keyboard.press('Escape');
  await expect(open).toHaveCount(0);
  await pay.click();
  await expect.poll(() => status(request, order.id), { timeout: 30000 }).toBe('paid');
  const secrets = await (await request.get('/api/secrets')).json();
  // No public response and no message carries the code. The Rust vault test checks the stored payload.
  expect(JSON.stringify(secrets)).not.toMatch(/"123"|cvc/i);
  expect(JSON.stringify(await messages(request))).not.toMatch(/"cvc":\s*"123"/);
});

// Maintainer, 2026-12-11: "neue adresse funktioniert nirgends". It is typed right in the pay card now.
test('pay card: a new address typed in the card closes the order and is for this purchase alone @step8', async ({ page, request }) => {
  test.setTimeout(120000);
  await idle(request);
  const out = await runAsOrbi(request, [orbiCall('orders', orderBody(`pay-addr-${Date.now()}`)), 'echo END'].join('\n'));
  expect(out).toContain('Bezahlkarte');
  const order = await lastOrder(request);
  await page.goto(`/#bot=${bot.id}`);
  const card = page.locator('form.chat-pay[data-status="pending"]').last();
  const id = await card.getAttribute('data-message-id');
  await card.locator('[data-pay-pick="address"]').click();
  await card.locator('[data-pay-option="address"][data-value="new"]').click();
  await expect(card.getByRole('button', { name: 'Adresse übernehmen' })).toBeVisible();
  // The card stays choosable while a new address is typed (maintainer, 2026-12-14): it goes on to the next pay card.
  await expect(card.locator('[data-pay-pick="card"], [data-pay="number"]').first()).toBeVisible();
  await card.locator('[data-pay="street"]').fill('Neuweg 3');
  await card.locator('[data-pay="zip"]').fill('10117');
  await card.locator('[data-pay="city"]').fill('Berlin-Mitte');
  // Off: the address is for this purchase alone. Only the user's switch makes it the default.
  const later = card.getByRole('switch', { name: 'Auch für spätere Käufe nehmen' });
  await expect(later).toHaveAttribute('aria-checked', 'false');
  await later.click();
  await expect(later).toHaveAttribute('aria-checked', 'true');
  await shot(page, 'bezahlkarte-neue-adresse');
  await later.press('Space');
  await expect(later).toHaveAttribute('aria-checked', 'false');
  const sent = page.waitForRequest(r => r.url().endsWith(`/orders/${order.id}/address`));
  await card.getByRole('button', { name: 'Adresse übernehmen' }).click();
  expect((await sent).postDataJSON()).not.toHaveProperty('makeDefault');
  const closed = page.locator(`.chat-pay[data-message-id="${id}"]`);
  await expect(closed).toHaveAttribute('data-status', 'readdress');
  await expect(closed).toContainText('Neuweg 3');
  expect(await status(request, order.id)).toBe('cancelled');
  const secrets = await (await request.get('/api/secrets')).json();
  expect(secrets.some(e => e.kind === 'address' && /^Lieferadresse/.test(e.name))).toBe(true);
  // Clean up: later tests (the other browser's run on the same server) expect only their own addresses.
  for (const e of secrets.filter(e => e.kind === 'address' && /^Lieferadresse/.test(e.name))) await request.delete(`/api/secrets/${e.id}`);
});

test('pay card: 0002 is declined, nothing paid, a new pay card comes @step8', async ({ page, request }) => {
  test.setTimeout(120000);
  const before = (await shopOrders(request)).length;
  const paidBefore = (await shopOrders(request)).filter(o => o.status === 'paid').length;
  const { order, card } = await payWith(page, request, `pay-no-${Date.now()}`, '4000 0000 0000 0002');
  await card.getByRole('button', { name: /bezahlen/ }).click();
  await expect.poll(() => status(request, order.id), { timeout: 30000 }).toBe('declined');
  await expect(page.locator('.chat-pay[data-status="declined"]').last()).toContainText('abgelehnt');
  await expect(page.locator('form.chat-pay[data-status="pending"]').last()).toBeVisible();
  await shot(page, 'bezahlkarte-abgelehnt');
  const shop = await shopOrders(request);
  expect(shop).toHaveLength(before + 1);
  expect(shop.at(-1).status).toBe('declined');
  expect(shop.filter(o => o.status === 'paid')).toHaveLength(paidBefore);
});

test('pay card: a wrong number never reaches the server @step8', async ({ page, request }) => {
  const { card } = await payWith(page, request, `pay-bad-${Date.now()}`, '4242 4242 4242 4241');
  const sent = [];
  page.on('request', r => { if (r.url().includes('/pay')) sent.push(r.url()); });
  await card.getByRole('button', { name: /bezahlen/ }).click();
  await expect(card.locator('.error')).toContainText('Kartennummer');
  expect(sent).toHaveLength(0);
});

test('pay card: narrow window, reduced motion, paid with the keyboard alone @step8', async ({ page, request }) => {
  test.setTimeout(120000);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const { order, card } = await payWith(page, request, `pay-key-${Date.now()}`, '4242 4242 4242 4242');
  // Every field and the button fit the narrow window.
  for (const el of await card.locator('input, button').all()) {
    const box = await el.boundingBox();
    if (!box) continue; // not drawn (hidden), so it cannot stick out
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(391);
  }
  expect(await card.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  // Enter in the last field submits the form, like the button.
  await card.locator('[data-pay="holder"]').press('Enter');
  await expect.poll(() => status(request, order.id), { timeout: 30000 }).toBe('paid');
  await expect(page.locator('.chat-pay[data-status="paid"]').last()).toContainText('Bezahlt');
  // Reduced motion: the switch to "Bezahlt" plays no animation (only the line of a working Orbi may breathe).
  expect(await page.evaluate(() => document.getAnimations().filter(a => a.playState === 'running' && Number(a.effect?.getComputedTiming().duration) > 0 && a.animationName !== 'chat-live-breath')
    .map(a => `${a.animationName || a.transitionProperty || 'js'} on ${a.effect.target?.outerHTML.slice(0, 120)}`))).toEqual([]);
  await shot(page, 'bezahlkarte-schmal-bezahlt');
});
