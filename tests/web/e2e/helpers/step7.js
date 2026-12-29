import { join } from 'node:path';
import { expect } from '@playwright/test';
import { orbiCall, runAsOrbi } from './orbi.js';
import { mkdirSync, readFileSync, rmSync, writeFileSync } from './remote.js';
import { shot } from './shots.js';

// Helpers shared by the step 7 specs (travel and acceptance): the primary Orbi, a fresh chat, light and dark proof shots,
// and the card contents the Orbi would send. Spec-specific things stay in the spec.

/** The primary Orbi. A spec calls `useBot(request)` in its beforeAll. */
export const ctx = { bot: null };
export async function useBot(request) {
  [ctx.bot] = await (await request.get('/api/bots')).json();
  return ctx.bot;
}

export const messages = async request => (await (await request.get(`/api/bots/${ctx.bot.id}/messages`)).json());
/** The Orbi's cards of one kind (approval, handoff, line, draft ...). */
export const cardsOf = async (request, kind) => (await messages(request)).filter(m => m.card?.kind === kind);
/** An empty chat; a live instance keeps the chats of earlier runs. */
export const fresh = async request => { await expect(async () => expect((await request.delete(`/api/bots/${ctx.bot.id}/messages`)).ok()).toBeTruthy()).toPass({ timeout: 15000 }); };
/** Waits until the Orbi's turn is over (a poll or the next script would find it busy). */
export const idle = request => expect(async () => expect((await (await request.get('/api/bots')).json()).find(b => b.id === ctx.bot.id).working).toBeFalsy()).toPass({ timeout: 30000 });

export async function openChat(page) {
  await page.goto(`/#bot=${ctx.bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
}

let shooting = false;
/** Light and dark shot of the chat (or of one element) in its current state, flipping the theme in the page. */
export async function both(page, name, locator = page.locator('#chatFeed')) {
  await page.waitForTimeout(500); // the feed redraws once after a change; shoot after it settles
  shooting = true; // WebKit reports the style that Playwright itself injects for a screenshot as a CSP violation; that is not the app's
  // The helper's trigger ("brain-test") and the fake claude's "brain-done" are test plumbing, not the flow: keep them out of the proof.
  await page.evaluate(() => {
    for (const bubble of document.querySelectorAll('#chatFeed .chat-bubble')) {
      if (/^brain-(test|done)$/.test(bubble.textContent.trim())) bubble.closest('.chat-run')?.style.setProperty('display', 'none');
    }
  });
  try {
    for (const theme of ['light', 'dark']) {
      await page.evaluate(value => { document.documentElement.dataset.theme = value; }, theme);
      await page.waitForTimeout(150);
      await shot(page, name, { theme, locator });
    }
  } finally { shooting = false; }
}
export const lastBlock = (page, type) => page.locator(`.blk--${type}`).last();
/** Collects Content-Security-Policy violations of the page (not the ones a screenshot causes). */
export const noViolations = page => { const found = []; page.on('console', m => { if (!shooting && /Content Security Policy|Refused to/.test(m.text())) found.push(m.text()); }); return found; };

// ---- card contents the Orbi sends (the same in the travel and the acceptance spec)
const flightRow = (airline, code, color, dep, arr, price, no, from, to, date) => ({ airline, code, color, cls: 'Economy', dep, arr, dur: '3 h 30 min', stops: 'Direkt', price, no, from, to, date, plane: 'Airbus A320' });
export const flights = () => ({
  type: 'flights', pax: '1 Erwachsener', cls: 'Economy', total: '262 €',
  tabs: [['Beste', '262 €'], ['Günstigste', '240 €'], ['Schnellste', '290 €']], // older Orbis still send it; the card sets its own badges
  legs: [
    { route: 'München → Lissabon', date: 'Fr., 15. Jan.', rows: [flightRow('TAP Air Portugal', 'TAP', '#2e7d32', '12:50', '15:20', '131 €', 'TP 553', 'MUC', 'LIS', 'Fr., 15. Jan.'), flightRow('Lufthansa', 'LH', '#05164d', '08:10', '10:45', '158 €', 'LH 1816', 'MUC', 'LIS', 'Fr., 15. Jan.')] },
    { route: 'Lissabon → München', date: 'Fr., 22. Jan.', rows: [flightRow('TAP Air Portugal', 'TAP', '#2e7d32', '16:05', '20:35', '131 €', 'TP 554', 'LIS', 'MUC', 'Fr., 22. Jan.'), flightRow('Lufthansa', 'LH', '#05164d', '11:20', '15:50', '149 €', 'LH 1817', 'LIS', 'MUC', 'Fr., 22. Jan.')] },
  ],
});
export const hotels = image => ({
  type: 'hotels', title: 'Lissabon · 15.–22. Jan.', nights: '7 Nächte', total: 3, items: [
    { name: 'Casa Alfama', image: `attachment:${image}`, price: '54 €', total: '378 €', rating: 4.6, area: 'Alfama', breakfast: 'inklusive', cancel: 'bis 2 Tage vorher gratis', lat: 38.7121, lon: -9.1303 },
    { name: 'Hotel Baixa', image: `attachment:${image}`, price: '81 €', total: '567 €', rating: 4.3, area: 'Baixa', lat: 38.7106, lon: -9.1388 },
    { name: 'Chiado Loft', image: `attachment:${image}`, price: '95 €', total: '665 €', rating: 4.8, area: 'Chiado', lat: 38.7105, lon: -9.1421 },
  ],
});
export const places = image => ({
  type: 'places', items: [
    { name: 'Taberna Sal Grosso', image: `attachment:${image}`, open: true, hours: 'Schließt um 23:00', kind: 'Essen & Trinken', price: '€€', address: 'Calçada do Forte 22', rating: 4.8, table: true, lat: 38.7118, lon: -9.1303 },
    { name: 'Miradouro da Graça', image: `attachment:${image}`, open: true, kind: 'Aussichtspunkt', address: 'Largo da Graça', rating: 4.7, lat: 38.7189, lon: -9.1311 },
  ],
});
export const calendarCard = () => ({
  type: 'calendar', free: 'Frei ab 15:30', items: [
    { date: '2026-12-09', from: '08:00', to: '09:30', title: 'Mathe-Klausur', where: 'Raum 204', color: '#3378ec' },
    { date: '2026-12-09', from: '11:00', to: '12:00', title: 'Elternsprechtag', where: 'Aula', color: '#d6001c' },
    { date: '2026-12-09', from: '14:00', to: '15:30', title: 'Konferenz', color: '#2e7d32' },
  ],
});
export const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==', 'base64');

// ---- the Orbi's calls that read (weather, place) and the kalender approval
export const orbiGet = route => `/usr/bin/curl -s -w ' HTTP=%{http_code}\\n' -H "Authorization: Bearer $ORBITBOT_TOKEN" "$ORBITBOT_URL/api/orbi/${route}"`;
export async function dropCalendarRules(request) {
  for (const rule of await (await request.get('/api/approval-rules')).json()) if (rule.reason === 'kalender') await request.delete(`/api/approval-rules/${rule.id}`);
}
export const askCalendar = orbiCall('approve', { reason: 'kalender', text: 'Liest deinen Kalender für Mittwoch, 9. Dez.' });

// ---- a run of the fake Orbi that a test starts itself (the mail trigger, a taught lesson): script in, output back
export const home = () => process.env.E2E_HOME;
/** The fake Orbi's next run: runs `script` with ORBITBOT_URL and ORBITBOT_TOKEN set; `answer` is its final word. */
export function nextRun(script, answer) {
  mkdirSync(join(home(), '.claude'), { recursive: true });
  writeFileSync(join(home(), '.claude', '.credentials.json'), '{}'); // the fake claude is signed in only for this run
  writeFileSync(join(home(), 'brain-run.out'), '');
  // A stale answer of an earlier test must not become this run's answer.
  if (answer) writeFileSync(join(home(), 'brain-run.answer'), answer);
  else rmSync(join(home(), 'brain-run.answer'), { force: true });
  writeFileSync(join(home(), 'brain-run.sh'), script);
}
/**
 * The script line that waits until the test writes `$HOME/<file>` (a test does so within seconds). It gives up after
 * `seconds`, below the 30 s that quiet() and idle() wait: a test that fails before it writes the file must not leave the
 * shared Orbi working for the next spec on this server.
 */
export const waitForFile = (file, seconds = 20) => `n=0; while [ ! -s "$HOME/${file}" ] && [ "$n" -lt ${seconds * 5} ]; do sleep 0.2; n=$((n + 1)); done`;
export const runOutput = () => readFileSync(join(home(), 'brain-run.out'), 'utf8');
/** Waits for the script's `echo END`. */
export const runEnded = () => expect(async () => expect(runOutput()).toContain('END')).toPass({ timeout: 30000 });
/** Signs the fake Claude out again (other specs expect that) and leaves no script or answer for a later run. */
export const endRun = () => {
  for (const file of [join('.claude', '.credentials.json'), 'brain-run.sh', 'brain-run.answer']) rmSync(join(home(), file), { force: true });
};

// ---- the fake Composio mailbox (tests/web/fixtures/fake-composio.mjs)
export const COMPOSIO = process.env.COMPOSIO_FAKE_URL || 'http://127.0.0.1:7422';
export const fake = async (path, body) => (await fetch(`${COMPOSIO}${path}`, body === undefined ? {} : { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) })).json();
export const pollMail = async (request, id) => (await request.post(`/api/routines/${id}/mail-poll`, { data: {} })).json();

// ---- shopping on the loopback fake shop (tests/web/fixtures/fake-shop.mjs); only the published test cards
export const SHOP = process.env.SHOP_ORIGIN;
export const ADDRESS = { name: 'Zuhause', kind: 'address', values: { name: 'Test User', street: 'Teststraße 1', zip: '10115', city: 'Berlin', country: 'DE' } };
export const CARD = { name: 'Testkarte', kind: 'payment_card', values: { number: '4242424242424242', expiry: '12/99', cvc: '123', holder: 'Test User' } };
/** The vault entry with this name; created when it is missing. Paying with a new card saves one under its own name. */
export async function ensureEntry(request, spec) {
  let found = (await (await request.get('/api/secrets')).json()).find(e => e.name === spec.name);
  if (!found) {
    expect((await request.post('/api/secrets', { data: spec })).ok()).toBeTruthy();
    found = (await (await request.get('/api/secrets')).json()).find(e => e.name === spec.name);
  }
  return found.id;
}
export const orderBody = (key, over = {}) => ({ checkoutUrl: `${SHOP}/checkout?p=p1`, shop: 'Kaffeeshop', items: [{ name: 'Kaffeebohnen 1 kg', qty: 1, unitCents: 1290 }], totalCents: 1290, currency: 'EUR', paymentKind: 'screen', idemKey: key, ...over });
export const createOrder = (request, body) => runAsOrbi(request, [orbiCall('orders', body), 'echo END'].join('\n'));
export const claimOrder = (request, id, body) => runAsOrbi(request, [orbiCall(`orders/${id}/status`, body), 'echo END'].join('\n'));
export const lastOrder = async request => (await (await request.get(`/api/bots/${ctx.bot.id}/orders`)).json())[0];
export const orderStatus = async (request, id) => (await (await request.get(`/api/orders/${id}`)).json()).status;
/** An approval card (a grant, the calendar); a purchase has the pay card instead. */
export const approvalCard = page => page.locator('.chat-approval').last();

/** The user opens the checkout page of the shop and pays with a test card; returns the page they land on. */
export async function payInShop(page, number) {
  const shopPage = await page.context().newPage();
  await shopPage.goto(`${SHOP}/checkout?p=p1`);
  await shopPage.locator('#cc-number').fill(number);
  await shopPage.locator('#cc-exp').fill('12/99');
  await shopPage.locator('#cc-cvc').fill('123');
  await shopPage.locator('#cc-name').fill('Test User');
  await shopPage.getByRole('button', { name: 'Zahlungspflichtig bestellen' }).click();
  return shopPage;
}

/** The open pay card of the chat (ADR 31): the one money approval of a purchase. */
export const payCard = page => page.locator('form.chat-pay[data-status="pending"]').last();
/** A checkout the pay recipe of the fake shop does not know: paying it falls back to the live screen (path A). */
export const SCREEN_CHECKOUT = () => `${SHOP}/kasse?p=p1`;

/** The Orbi asks to buy: the pay card shows the total and never offers "Immer erlauben" (money is never waived). */
export async function askToBuy(page, request, key, body = orderBody(key)) {
  expect(await createOrder(request, body)).toContain('"status":"pending"');
  const order = await lastOrder(request);
  await expect(payCard(page)).toBeVisible();
  await expect(payCard(page).getByRole('button', { name: 'Immer erlauben' })).toHaveCount(0);
  return order;
}
/** The user types a PUBLISHED test card into the pay card and presses "… bezahlen": that is the approval. */
export async function payWithCard(page, number) {
  const card = payCard(page);
  if (await card.locator('[data-pay-pick="card"]').count()) {
    await card.locator('[data-pay-pick="card"]').click();
    await card.locator('[data-pay-option="card"][data-value="new"]').click();
  }
  await card.locator('[data-pay="number"]').fill(number);
  await card.locator('[data-pay="expiry"]').fill('12/99');
  await card.locator('[data-pay="cvc"]').fill('123');
  await card.locator('[data-pay="holder"]').fill('Test User');
  // One click only: a click that gets lost must turn the test red.
  await card.getByRole('button', { name: /bezahlen/ }).click();
}
/** Path A: the order's checkout is one the server cannot fill, so paying the card hands the live screen to the user. */
export async function allowAndHandoff(page, request, order) {
  await payWithCard(page, '4242 4242 4242 4242');
  await expect.poll(() => orderStatus(request, order.id), { timeout: 25000 }).toBe('paying');
  const handoff = page.locator('.chat-handoff').last();
  await expect(handoff).toBeVisible();
  return handoff;
}
/** The user clicks Fertig; the server has the confirmation and the Orbi's wake-up turn is over. */
export async function clickFertig(request, order, handoff) {
  await handoff.getByRole('button', { name: 'Erledigt' }).click();
  await expect.poll(async () => (await (await request.get(`/api/orders/${order.id}`)).json()).confirmedByUser).toBe(true);
  await idle(request);
}
/** Path A from start to end: the pay card, the shop page with the test card 4242, Fertig; the Orbi claims it paid.
 * For an order whose total is not the fake shop's price (a flight), which the server would refuse to pay. */
export async function buyOnScreen(page, request, key, body) {
  const order = await askToBuy(page, request, key, { ...body, checkoutUrl: SCREEN_CHECKOUT() });
  const handoff = await allowAndHandoff(page, request, order);
  const shopPage = await payInShop(page, '4242 4242 4242 4242');
  await expect(shopPage).toHaveURL(/\/confirm\//);
  const number = (await shopPage.locator('body').textContent()).match(/[A-Z]-\d+|\d{4,}/)?.[0] ?? 'A-1';
  await shopPage.close();
  await clickFertig(request, order, handoff);
  expect(await claimOrder(request, order.id, { status: 'paid', number, totalCents: body.totalCents })).toMatch(/"status":"paid".* HTTP=200/);
  await expect(page.locator('.blk--order').last()).toContainText(number);
  return { order, number };
}
/** The whole purchase as a user does it: the pay card with the test card 4242; the server pays the fake shop once. */
export async function buy(page, request, key, body = orderBody(key), { shotName } = {}) {
  const order = await askToBuy(page, request, key, body);
  if (shotName) await both(page, `${shotName}-freigabe`);
  await payWithCard(page, '4242 4242 4242 4242');
  await expect.poll(() => orderStatus(request, order.id), { timeout: 30000 }).toBe('paid');
  const number = (await (await request.get(`/api/orders/${order.id}`)).json()).orderNo;
  expect(number).toBeTruthy();
  await expect(page.locator('.blk--order').last()).toContainText(number);
  await idle(request);
  return { order, number };
}
