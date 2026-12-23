import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { orbiCall, readPages, runAsOrbi } from './helpers/orbi.js';

// Step 8, real brand logos (maintainer 2026-12-10, "das echte Lufthansa Logo"): flights, products, parcels, hotels and
// the pay card show the vendored Simple Icons marks (core/brand-marks.js); an unknown brand keeps its letter badge.
// Proof screenshots go to LOGO_SHOTS/<engine>-<theme>-<name>.png when it is set, else into the test's output folder.
const shot = (page, theme, name) => {
  const file = `${page.context().browser()?.browserType().name()}-${theme}-${name}.png`;
  if (!process.env.LOGO_SHOTS) return test.info().outputPath(file);
  mkdirSync(process.env.LOGO_SHOTS, { recursive: true });
  return join(process.env.LOGO_SHOTS, file);
};

test.describe.configure({ mode: 'serial' });

let bot;
const flight = (airline, code, color, dep, arr, price) => ({ airline, code, color, cls: 'Economy', dep, arr, dur: '2 h 30 min', price });
const CARDS = {
  flights: { type: 'flights', pax: '1 Erwachsener', cls: 'Economy', total: '262 €', legs: [{ route: 'München → Lissabon', date: 'Fr., 15. Jan.', rows: [
    flight('Lufthansa', 'LH', '#05164d', '09:40', '13:05', '231 €'), flight('easyJet', 'U2', '#ff6600', '20:05', '22:25', '149 €'),
    flight('Ryanair', 'FR', '#073590', '06:10', '08:35', '99 €'), flight('Orbit Air', 'OA', '#2e7d32', '12:50', '15:20', '262 €'),
  ] }] },
  products: { type: 'products', items: [
    { name: 'Billy Regal', shop: 'IKEA', price: '49,99 €', url: 'https://www.ikea.com/de/de/p/billy-1/' }, { name: 'Kopfhörer', shop: 'MediaMarkt', price: '89,00 €', url: 'https://www.vergleich.example/kopfhoerer' },
    { name: 'Ghost 16', shop: 'Zalando', price: '114,99 €', url: 'https://www.zalando.de/ghost-16.html' }, { name: 'Laufsocken', shop: 'Laden um die Ecke', color: '#6d4c41', price: '9,99 €', url: 'https://www.vergleich.example/laufsocken' },
  ] },
  parcel: { type: 'parcel', carrier: 'DHL Paket', number: '00340434161234567890', status: 'In Zustellung', shop: 'Zalando', eta: 'Heute, 14–16 Uhr', progress: 0.7 },
  hotels: { type: 'hotels', title: 'Lissabon · 15.–22. Jan.', nights: '7 Nächte', total: 3, items: [
    { name: 'Hilton Lisbon', price: '189 €', rating: 4.5 }, { name: 'Baixa House', price: '126 €', rating: 4.8, url: 'https://www.booking.com/hotel/pt/baixa.html' },
    { name: 'Casa Alfama', price: '54 €', rating: 4.6 },
  ] },
};
const messages = async request => (await (await request.get(`/api/bots/${bot.id}/messages`)).json());

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  [bot] = await (await request.get('/api/bots')).json();
  await request.post(`/api/bots/${bot.id}/pause`, { data: { paused: false } });
  if (!(await (await request.get('/api/secrets')).json()).some(e => e.kind === 'address')) {
    const address = { name: 'Zuhause', kind: 'address', values: { name: 'Test User', street: 'Teststraße 1', zip: '10115', city: 'Berlin', country: 'DE' } };
    expect((await request.post('/api/secrets', { data: address })).ok()).toBeTruthy();
  }
});
test.afterAll(async ({ request }) => { await request.put('/api/settings', { data: { theme: 'system' } }); });

test('block cards show the real brand logos @step8', async ({ request, page }) => {
  const violations = [];
  page.on('console', m => { if (/Content Security Policy|Refused to/.test(m.text())) violations.push(m.text()); });
  for (const [type, card] of Object.entries(CARDS)) {
    const out = await runAsOrbi(request, [readPages(card), orbiCall('show', { card, text: `Hier die ${type}.` }), 'echo END'].join('\n'));
    expect(out, type).toMatch(/"shown":true.* HTTP=200/);
  }
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);

  const fl = page.locator('.blk--flights').last();
  await expect(fl.locator('.blk-flight__row .brand-logo')).toHaveCount(3);
  await expect(fl.locator('.blk-flight__row .brand-logo svg path').first()).toHaveAttribute('fill', '#05164D');
  await expect(fl.locator('.blk-flight__row').nth(3).locator('.blk-logo')).toHaveText('OA');

  const pr = page.locator('.blk--products').last();
  await expect(pr.locator('.blk-logo.brand-logo')).toHaveCount(3); // without photos a list with the shops
  await expect(pr.locator('.blk-logo').nth(3)).toHaveText('L');

  const pa = page.locator('.blk--parcel').last();
  await expect(pa.locator('.blk-progress__carrier.brand-logo')).toHaveAttribute('aria-label', 'DHL');
  await expect(pa.locator('.blk-progress__carrier rect')).toHaveAttribute('fill', '#FFCC00');

  const ho = page.locator('.blk--hotels').last();
  await expect(ho.locator('.blk-hotel__brand [role="img"]')).toHaveCount(2);
  await expect(ho.locator('.blk-hotel__brand [aria-label="Booking.com"]')).toHaveCount(1);
  expect(violations).toEqual([]);

  // Proof pictures: each card again as the newest message (in view at the bottom of the chat), in both themes.
  await page.emulateMedia({ reducedMotion: 'reduce' });
  for (const theme of ['light', 'dark']) {
    await request.put('/api/settings', { data: { theme } });
    for (const [type, card] of Object.entries(CARDS)) {
      await runAsOrbi(request, [orbiCall('show', { card, text: `Hier die ${type}.` }), 'echo END'].join('\n'));
      await page.reload();
      await expect(page.locator('#connection')).toHaveText(/Live/);
      const block = page.locator(`.blk--${type}`).last();
      await expect(block).toBeVisible();
      await page.waitForTimeout(500);
      await page.screenshot({ path: shot(page, theme, type), clip: await block.boundingBox() });
    }
  }
});

test('the pay card shows the shop logo and the card scheme @step8', async ({ request, page }) => {
  const card = { name: 'Logo-Testkarte', kind: 'payment_card', values: { number: '4242 4242 4242 4242', holder: 'Test User', expiry: '12/99' } };
  const secrets = await (await request.get('/api/secrets')).json();
  if (!secrets.some(e => e.name === card.name)) expect((await request.post('/api/secrets', { data: card })).ok()).toBeTruthy();
  const order = { checkoutUrl: 'https://www.zalando.de/checkout', shop: 'Zalando', items: [{ name: 'Ghost 16, Größe 43', qty: 1 }], totalCents: 11499, currency: 'EUR', idemKey: `logos-${Date.now()}-${test.info().project.name}` };
  const out = await runAsOrbi(request, [orbiCall('orders', order), 'echo END'].join('\n'));
  expect(out).toContain('Bezahlkarte');
  const pay = (await messages(request)).filter(m => m.card?.kind === 'payCard').at(-1);
  expect(pay.card.savedCard?.brand).toBe('visa');

  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const form = page.locator(`form.chat-pay[data-message-id="${pay.id}"]`);
  await expect(form.locator('.approval-card__header .chat-pay-logo.brand-logo')).toBeVisible();
  // The real mark without a white tile (maintainer, 2026-12-11).
  await expect(form.locator('[data-pay-pick="card"] [aria-label="Visa"]')).toBeVisible();
  expect(await form.locator('[data-pay-pick="card"] .chat-pay-card').evaluate(el => getComputedStyle(el).backgroundColor)).toBe('rgba(0, 0, 0, 0)');
  for (const theme of ['light', 'dark']) {
    await request.put('/api/settings', { data: { theme } });
    await page.reload();
    await expect(page.locator('#connection')).toHaveText(/Live/);
    await expect(form).toBeVisible();
    await form.screenshot({ path: shot(page, theme, 'pay-saved') });
  }
  // Another card: the scheme appears while typing, from the first digits only.
  await form.locator('[data-pay-pick="card"]').click();
  await form.locator('[data-pay-option="card"][data-value="new"]').click();
  const number = form.locator('[data-pay="number"]');
  await number.fill('5555 5555');
  await expect(form.locator('[data-pay-scheme] [aria-label="MasterCard"]')).toBeVisible();
  await form.screenshot({ path: shot(page, 'dark', 'pay-typed') });
  await number.fill('');
  await expect(form.locator('[data-pay-scheme] svg')).toHaveCount(0);
});
