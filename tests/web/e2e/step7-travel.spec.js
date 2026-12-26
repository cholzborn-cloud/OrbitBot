import { expect, test } from '@playwright/test';
import { orbiCall, runAsOrbi, runAsRoutine } from './helpers/orbi.js';
import {
  askCalendar, both, calendarCard, ctx, dropCalendarRules, flights, fresh, hotels, lastBlock, messages, noViolations, openChat, orbiGet, places, useBot, PNG,
} from './helpers/step7.js';

// Step 7, travel and everyday track (@step7): flights, hotels, train, weather, places, table, calendar and the map.
// The Orbi is the fake `claude` running a script (helpers/orbi.js). The free public services (Photon, Bright Sky,
// Open-Meteo, Nominatim, OpenFreeMap) are replaced by tests/web/fixtures/fake-travel.mjs, so these tests never reach the internet.
// Proof screenshots go to tests/web/gallery/shots/step7/{light,dark}/<name>.png (see helpers/shots.js).
const FAKE = `http://127.0.0.1:${process.env.E2E_TRAVEL_PORT || Number(process.env.E2E_PORT || '7431') + 100}`; // the same default as playwright.config.js
const LOCAL = !process.env.ORBITBOT_TEST_URL || !!process.env.E2E_TRAVEL_PORT; // the fake runs next to a local server, or the live config reaches it through the tunnel

test.describe.configure({ mode: 'serial' });

let image;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  await useBot(request);
  const upload = await request.post(`/api/bots/${ctx.bot.id}/attachments?name=hotel.png`, { headers: { 'content-type': 'image/png' }, data: PNG });
  expect(upload.ok()).toBeTruthy();
  image = (await upload.json()).id;
});
test.afterAll(async ({ request }) => { await request.put('/api/settings', { data: { theme: 'system' } }); });

const hits = async request => (await request.get(`${FAKE}/__hits`)).json();

// ---------------------------------------------------------------- flug
test('flug: Treffer, Details, Rückflug, Buchen zeigt die Flugscheine und schickt die Anfrage @step7', async ({ request, page }) => {
  const violations = noViolations(page);
  await fresh(request);
  const out = await runAsOrbi(request, [orbiCall('show', { card: flights(), text: 'Der TAP-Flug um 12:50 ist mein Tipp: direkt und günstig.' }), 'echo END'].join('\n'));
  expect(out).toMatch(/"shown":true.* HTTP=200/);
  await openChat(page);
  const card = lastBlock(page, 'flights');
  await expect(card.locator('.blk-flight')).toHaveCount(2);
  await expect(card).toContainText('München → Lissabon');
  await both(page, 'flug-treffer');
  await card.locator('[data-pick="1"]').click();
  await expect(card.locator('.is-picked [data-pick="1"]')).toHaveCount(1);
  await card.locator('[data-pick="0"]').click();
  await expect(card.locator('.is-picked')).toContainText('MUC');
  await both(page, 'flug-details');
  await card.getByRole('button', { name: 'Weiter', exact: true }).click();
  await expect(card).toContainText('Lissabon → München');
  await expect(card.locator('[data-book]')).toHaveText('Buchen');
  await both(page, 'flug-rueckflug');
  await page.locator('#chatInput').fill('Mein eigener Entwurf');
  await card.locator('[data-book]').click();
  const ask = page.locator('.modal:not([inert]) .blk-ask');
  await expect(ask.locator('.blk-pass')).toHaveCount(2);
  await expect(ask).toContainText(/TP 553.*TP 554.*262\s*€/s);
  await both(page, 'flug-buchen', ask);
  await ask.locator('.blk-ask__wish input').fill('Fensterplatz');
  expect((await messages(request)).filter(m => m.role === 'user' && /TP 553/.test(m.text))).toHaveLength(0);
  expect(await page.locator('.approval-card[data-message-id]').count()).toBe(0);
  // The button of the sheet sends the request as the user's message; the sheet closes once it is there.
  await ask.getByRole('button', { name: 'Buchen' }).click();
  await expect(ask).toHaveCount(0);
  await expect(page.locator('#chatInput')).toHaveValue('Mein eigener Entwurf');
  await expect(async () => expect((await messages(request)).filter(m => m.role === 'user' && /TP 553.*TP 554.*262\s*€.*Wunsch: Fensterplatz/s.test(m.text))).toHaveLength(1)).toPass({ timeout: 10000 });
  await expect(async () => expect((await (await request.get('/api/bots')).json()).find(b => b.id === ctx.bot.id).working).toBeFalsy()).toPass({ timeout: 20000 });
  // Money never goes through a plain approval (ADR 29 D2): the server refuses `approve --reason geld`
  // and shows no card. Booking through an order is wave 2 (step7-selfbuy).
  const approve = orbiCall('approve', { reason: 'geld', text: 'Bucht TP 553 und TP 554 für 262 €.' });
  const out2 = await runAsOrbi(request, [approve, 'echo END'].join('\n'));
  expect(out2).toMatch(/use_order.* HTTP=409/);
  expect(await page.locator('.approval-card[data-message-id]').count()).toBe(0);
  expect(violations).toEqual([]);
});

test('flug: Reisetag-Routine und die Zeile Verspätet @step7', async ({ request, page }) => {
  await fresh(request);
  const day = new Date(Date.now() + 10 * 86_400_000), pad = n => String(n).padStart(2, '0');
  const at = `${day.getFullYear()}-${pad(day.getMonth() + 1)}-${pad(day.getDate())} 06:00`;
  const routine = { name: 'Flugstatus TP 553', at, instruction: 'Prüf im Browser den Status von TP 553. Meld Verspätung mit einer Statuszeile.' };
  const line = { type: 'line', icon: 'plane', title: 'Reisetag', text: 'TP 553 · Status wird am Flugtag um 06:00 geprüft' };
  const out = await runAsOrbi(request, [orbiCall('routines', routine), orbiCall('show', { card: line }), orbiCall('say', { text: 'Gebucht. Am Reisetag prüfe ich den Status von TP 553.', final: true }), 'echo END'].join('\n'));
  expect(out).toMatch(/"name":"Flugstatus TP 553".* HTTP=201/);
  const id = /"id":"([^"]+)"/.exec(out)[1];
  const created = out.split('\n')[0];
  expect(created).toContain(`"nextRunAt":${Date.parse(`${at.replace(' ', 'T')}:00`)}`); // one time, at 06:00 on the travel day
  await openChat(page);
  await expect(page.locator('.chat-system', { hasText: 'Reisetag' }).last()).toContainText('06:00');
  await both(page, 'flug-reisetag');
  // The routine ran in the browser and found a delay: a status line, then one sentence.
  const late = { type: 'line', icon: 'plane', title: 'Verspätet', text: 'TP 553 · 40 min später, Gate B12' };
  // ... as a run of that one-time routine (the clock's run), so the lines belong to the routine and not to a plain turn.
  const runsBefore = (await (await request.get(`/api/routines/${id}/runs`)).json()).length;
  const out2 = await runAsRoutine(request, id, [orbiCall('show', { card: late }), orbiCall('say', { text: 'TP 553 hebt 40 Minuten später ab. Du hast mehr Zeit zum Frühstück.', final: true }), 'echo END'].join('\n'));
  expect(out2.match(/HTTP=200/g)).toHaveLength(2);
  const runs = await (await request.get(`/api/routines/${id}/runs`)).json();
  expect(runs.length).toBe(runsBefore + 1);
  expect(runs[0].trigger).toBe('schedule');
  await expect(page.locator('.chat-system', { hasText: 'Verspätet' }).last()).toContainText('Gate B12');
  await both(page, 'flug-verspaetet');
  await request.delete(`/api/routines/${id}`);
});

// ---------------------------------------------------------------- hotel
test('hotel: Karte mit Preisen, Seite des Hotels und Buchen @step7', async ({ request, page }) => {
  const violations = noViolations(page);
  await fresh(request);
  const out = await runAsOrbi(request, [orbiCall('show', { card: hotels(image), text: 'Casa Alfama ist mein Tipp: Frühstück dabei, gratis stornierbar.' }), 'echo END'].join('\n'));
  expect(out).toMatch(/"shown":true.* HTTP=200/);
  await openChat(page);
  const card = lastBlock(page, 'hotels');
  // The map is always there: the server's picture, one pin and one photo card with the price per hotel.
  await expect(card.locator('.mv-pin')).toHaveCount(3);
  await expect(card.locator('.mv-card').first()).toContainText('€/Nacht');
  await expect(card.locator('.mv-credit')).toContainText('© OpenStreetMap');
  await expect.poll(() => card.locator('.mv-img').evaluate(i => i.complete && i.naturalWidth > 0)).toBe(true);
  await both(page, 'hotel-karte');
  await card.locator('.mv-card', { hasText: 'Casa Alfama' }).click();
  const dialog = page.locator('.modal:not([inert]) .blk-dialog');
  await expect(dialog).toContainText('Casa Alfama');
  await expect(dialog).toContainText('378 €');
  if (LOCAL) await expect(dialog).toContainText('Rua Direita'); // the server adds what OpenStreetMap knows
  await both(page, 'hotel-details', page.locator('.modal:not([inert]) .blk-dialog'));
  await dialog.getByRole('button', { name: 'Buchen' }).click();
  const ask = page.locator('.modal:not([inert]) .blk-ask');
  await expect(ask).toContainText(/Casa Alfama.*378 €/s);
  expect((await messages(request)).filter(m => m.role === 'user' && /Casa Alfama/.test(m.text))).toHaveLength(0);
  await both(page, 'hotel-buchen', ask);
  await page.keyboard.press('Escape');
  await expect(ask).toHaveCount(0);
  expect(violations).toEqual([]);
});

// ---------------------------------------------------------------- zug: a message and the approval, no card
test('zug: eine Nachricht und die Freigabe für Geld @step7', async ({ request, page }) => {
  await fresh(request);
  await openChat(page);
  const text = 'Beste Verbindung: ICE 595, München Hbf 08:14 → Hamburg Hbf 14:02, ein Umstieg in Hannover, Sparpreis 49,90 €. Ohne Stornomöglichkeit.';
  // ADR 29 D2: money never goes through a plain approval. The server refuses it; booking is an order (wave 2).
  const out = await runAsOrbi(request, [orbiCall('say', { text }), orbiCall('approve', { reason: 'geld', text: 'Kauft das Ticket ICE 595 für 49,90 €.' }), 'echo END'].join('\n'));
  expect(out).toMatch(/use_order.* HTTP=409/);
  await expect(page.locator('#chatColumn')).toContainText('ICE 595');
  expect(await page.locator('.blk').count()).toBe(0); // no card for a train
  expect(await page.locator('.approval-card[data-message-id]').count()).toBe(0);
  await both(page, 'zug');
});

// ---------------------------------------------------------------- wetter
test('wetter: Bright Sky in Deutschland, Open-Meteo sonst, 15 Minuten aus dem Speicher @step7', async ({ request, page }) => {
  test.skip(!LOCAL, 'the fake services run next to a local server only');
  await fresh(request);
  await request.post(`${FAKE}/__reset`);
  // The server keeps an answer for 15 minutes per place text: a tag in the text keeps a second run of this spec from hitting that cache.
  const tag = Date.now().toString(36);
  const get = (place, days) => orbiGet(`weather?place=${encodeURIComponent(place)}&days=${days}`);
  const out = await runAsOrbi(request, [get(`München ${tag}`, 4), get(`München ${tag}`, 4), get(`Lissabon ${tag}`, 3), get('Nirgendwoxyz', 3), get('', 3), orbiGet('weather?place=Lissabon&days=99'), 'echo END'].join('\n'));
  const lines = out.split('\n');
  expect(lines[0]).toMatch(/"city":"München".* HTTP=200/);
  expect(lines[0]).toContain('"type":"weather"');
  expect(lines[2]).toMatch(/"city":"Lissabon".* HTTP=200/);
  expect(lines[3]).toMatch(/"code":"place_not_found".* HTTP=404/);
  expect(lines[4]).toMatch(/"code":"query_invalid".* HTTP=400/);
  expect(lines[5]).toMatch(/"code":"query_invalid".* HTTP=400/);
  const counts = await hits(request);
  // München twice (the second from the memory), Lissabon once, an unknown place asks Photon only: Photon 3, Bright Sky 2 (current and hourly, once), Open-Meteo 1.
  expect(counts.brightsky).toBe(2);
  expect(counts.openmeteo).toBe(1);
  expect(counts.photon).toBe(3);
  expect(counts.userAgents.length).toBeGreaterThan(0);
  for (const agent of counts.userAgents) expect(agent).toMatch(/^OrbitBot\/[\d.]+( \(\+https:\/\/[^\s@)]+\))?$/);
  // The answer is the card: show it exactly as the server returned it.
  const card = JSON.parse(lines[0].replace(/ HTTP=\d+$/, ''));
  expect(card.days).toHaveLength(4);
  expect(card.hours[0][0]).toBe('Jetzt');
  await runAsOrbi(request, [orbiCall('show', { card, text: 'In München bleibt es kalt. Mit Schnee am Donnerstag.' }), 'echo END'].join('\n'));
  await openChat(page);
  const block = lastBlock(page, 'weather');
  await expect(block).toContainText('München');
  await expect(block.locator('.blk-wx__days li')).toHaveCount(4);
  await both(page, 'wetter');
});

// ---------------------------------------------------------------- orte
test('orte: Liste, Karte, Details mit Route und Tisch; Photon-Suche @step7', async ({ request, page }) => {
  const violations = noViolations(page);
  await fresh(request);
  let search = '';
  if (LOCAL) {
    await request.post(`${FAKE}/__reset`);
    search = await runAsOrbi(request, [orbiGet('place?q=Taberna&limit=3'), orbiGet('place?q='), 'echo END'].join('\n'));
    const [found, empty] = search.split('\n');
    const result = JSON.parse(found.replace(/ HTTP=\d+$/, ''));
    expect(result.places[0]).toMatchObject({ name: 'Taberna Sal Grosso', kind: 'Restaurant', lat: 38.7118, lon: -9.1303, opening_hours: 'Mo-Su 12:00-23:00' });
    expect(result.places[0].address).toContain('Calçada do Forte 22');
    expect(empty).toMatch(/"code":"query_invalid".* HTTP=400/);
    expect((await hits(request)).photon).toBe(1);
  }
  await runAsOrbi(request, [orbiCall('show', { card: places(image), text: 'Zwei Tipps in der Alfama. Die Taberna hat noch bis 23:00 offen.' }), 'echo END'].join('\n'));
  // The large picture comes before any click or hover: the map is in sight.
  const ahead = page.waitForRequest(r => r.url().includes('/api/map?') && Number(new URL(r.url()).searchParams.get('w')) > 1000);
  await openChat(page);
  const card = lastBlock(page, 'places');
  await ahead;
  // The map is always there, with a photo card at both places; the list below would only repeat them.
  await expect(card.locator('.mv-card')).toHaveCount(2);
  await expect(card.locator('.blk-place').first()).toBeHidden();
  await expect.poll(() => card.locator('.mv-img').evaluate(i => i.complete && i.naturalWidth > 0)).toBe(true);
  await both(page, 'orte-liste');
  // The large map: a drag moves it, a tap on a card opens that place in the same window, Escape goes back to the map.
  await card.locator('.mv-open').click({ position: { x: 8, y: 200 } });
  const large = page.locator('.mw .mv--live'), name = page.locator('.mw-page:not(.is-old) .mw-name');
  const pinAt = () => large.locator('.mv-pin').first().evaluate(el => Math.round(el.getBoundingClientRect().x));
  await expect(page.locator('.mw.is-open')).toBeVisible(); // it has grown out of the card
  const before = await pinAt(), box = await large.boundingBox();
  await page.mouse.move(box.x + 40, box.y + box.height - 60);
  await page.mouse.down();
  for (let x = 60; x <= 140; x += 20) { await page.mouse.move(box.x + x, box.y + box.height - 60); await page.waitForTimeout(12); } // as fast as a hand
  await page.waitForTimeout(150); // the hand rests: the map stays where it is let go
  await page.mouse.up();
  expect(await pinAt() - before).toBe(100);
  await large.locator('.mv-card').nth(1).click();
  await expect(name).toHaveText('Miradouro da Graça');
  await expect(page.locator('.modal')).toHaveCount(1);
  await page.keyboard.press('Escape');
  await expect(name).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(large).toHaveCount(0);
  await card.locator('.mv-card').first().click();
  const dialog = page.locator('.modal:not([inert]) .blk-dialog');
  await expect(dialog).toContainText('Calçada do Forte 22');
  if (LOCAL) for (const text of ['+351 21 598 2212', 'Montag', '12:00–23:00', 'Portugiesisch', 'Draußen sitzen']) await expect(dialog).toContainText(text); // the server adds what OpenStreetMap knows
  await expect(dialog.getByRole('button', { name: 'Tisch reservieren' })).toBeVisible();
  await both(page, 'orte-details', page.locator('.modal:not([inert]) .blk-dialog'));
  // In a browser the button opens Apple Maps on the web, the arrow offers Google Maps; the phone number is a tel: link.
  // The link is caught here: macOS hands maps.apple.com from WebKit straight to the Maps app, without a tab.
  await page.evaluate(() => document.addEventListener('click', e => { const a = e.target.closest?.('a[target="_blank"]'); if (a) { e.preventDefault(); window.openedLink = a.href; } }, true));
  const opens = async click => { await page.evaluate(() => { window.openedLink = ''; }); await click(); await expect.poll(() => page.evaluate(() => window.openedLink)).not.toBe(''); return page.evaluate(() => window.openedLink); };
  expect(await opens(() => dialog.getByRole('button', { name: 'In Karten öffnen' }).click())).toMatch(/^https:\/\/maps\.apple\.com\/\?address=Cal%C3%A7ada.*&q=Taberna%20Sal%20Grosso&ll=38\.7118,-9\.1303$/);
  await dialog.getByRole('button', { name: 'Andere Karten-App' }).click();
  await expect.poll(() => page.evaluate(() => { // the menu is as wide as the button it belongs to
    const menu = document.querySelector('.mw-apps').getBoundingClientRect(), button = document.querySelector('.modal:not([inert]) .mw-maps').getBoundingClientRect();
    return Math.abs(menu.left - button.left) <= 1 && Math.abs(menu.right - button.right) <= 1;
  })).toBe(true);
  expect(await opens(() => page.getByRole('menuitem', { name: 'Google Maps' }).click())).toMatch(/^https:\/\/www\.google\.com\/maps\/search\/\?api=1&query=Taberna%20Sal%20Grosso/);
  if (LOCAL) await expect(dialog.locator('a[href="tel:+351215982212"]')).toHaveText('+351 21 598 2212');
  await dialog.getByRole('button', { name: 'Tisch reservieren' }).click();
  const ask = page.locator('.modal:not([inert]) .blk-ask');
  await expect(ask).toContainText('Taberna Sal Grosso');
  await both(page, 'orte-tisch', ask);
  await page.keyboard.press('Escape');
  await expect(ask).toHaveCount(0);
  expect((await messages(request)).filter(m => m.role === 'user' && /Bitte reservier/.test(m.text))).toHaveLength(0);
  expect(violations).toEqual([]);
});

// ---------------------------------------------------------------- tisch
test('tisch: Fragen, Tisch anfragen schickt den Auftrag, dann die Zeile Im Kalender @step7', async ({ request, page }) => {
  await fresh(request);
  const table = { type: 'table', place: 'Taberna Sal Grosso', people: 2, when: 'Mi., 9. Dez. · 19:00', hint: 'z. B. Fensterplatz' };
  await runAsOrbi(request, [orbiCall('show', { card: table, text: 'Ich habe 19:00 Uhr für zwei Personen vorbereitet.' }), orbiCall('question', { title: 'Soll es drinnen oder draußen sein?', options: ['Drinnen', 'Draußen'] }), 'echo END'].join('\n'));
  await openChat(page);
  await expect(lastBlock(page, 'table')).toContainText('Taberna Sal Grosso');
  await expect(page.getByText('Soll es drinnen oder draußen sein?').last()).toBeVisible();
  await both(page, 'tisch-fragen');
  await lastBlock(page, 'table').locator('.blk-note__in').fill('Fensterplatz');
  await lastBlock(page, 'table').getByRole('button', { name: 'Tisch anfragen' }).click();
  await expect.poll(async () => (await messages(request)).filter(m => m.role === 'user' && m.text === 'Reservier einen Tisch für 2 im Taberna Sal Grosso, Mi., 9. Dez. · 19:00. Wunsch: Fensterplatz').length).toBe(1);
  await expect(async () => expect((await (await request.get('/api/bots')).json()).find(b => b.id === ctx.bot.id).working).toBeFalsy()).toPass({ timeout: 20000 });
  // After the user's own sentence the Orbi reserves in the browser and posts what it put into the calendar.
  const line = { type: 'line', icon: 'calendar', title: 'Im Kalender', text: 'Taberna Sal Grosso · Mi., 19:00 · 2 Personen' };
  const out = await runAsOrbi(request, [orbiCall('show', { card: line }), orbiCall('say', { text: 'Reserviert: Taberna Sal Grosso, Mittwoch 19:00, zwei Personen, Fensterplatz.', final: true }), 'echo END'].join('\n'));
  expect(out.match(/HTTP=200/g)).toHaveLength(2);
  await expect(page.locator('.chat-system', { hasText: 'Im Kalender' }).last()).toContainText('19:00');
  await both(page, 'tisch-reserviert');
});

// ---------------------------------------------------------------- kalender
const askRule = request => request.post('/api/approval-rules', { data: { reason: 'kalender', mode: 'ask' } });

test('kalender: ohne Regel zeigt der erste Blick die Termine, ohne Karte @step7', async ({ request, page }) => {
  await dropCalendarRules(request);
  await fresh(request);
  await openChat(page);
  const out = await runAsOrbi(request, [askCalendar, orbiCall('show', { card: calendarCard(), text: 'Morgen ist früh Klausur, dann Elternsprechtag. Ab 15:30 bist du frei.' }), 'echo END'].join('\n'));
  expect(out).toMatch(/"status":"allowed".* HTTP=200/);
  const card = lastBlock(page, 'calendar');
  await expect(card.locator('.blk-event')).toHaveCount(3);
  await expect(card).toContainText('Frei ab 15:30');
  expect(await page.locator('.approval-card[data-message-id]').count()).toBe(0);
  await both(page, 'kalender-ohne-karte');
});

test('kalender: "Erst fragen" fragt, Erlauben, dann die Termine @step7', async ({ request, page }) => {
  await dropCalendarRules(request);
  expect((await askRule(request)).status()).toBe(201);
  await fresh(request);
  await openChat(page);
  const run = runAsOrbi(request, [askCalendar, orbiCall('show', { card: calendarCard(), text: 'Morgen ist früh Klausur, dann Elternsprechtag. Ab 15:30 bist du frei.' }), 'echo END'].join('\n'));
  const ask = page.locator('.approval-card[data-message-id]').last();
  await expect(ask).toContainText('Kalender', { timeout: 20000 });
  await expect(ask.locator('[data-approval="always"]')).toBeVisible();
  await both(page, 'kalender-fragen');
  await ask.locator('[data-approval="allow"]').click();
  const out = await run;
  expect(out).toMatch(/"status":"allowed".* HTTP=200/);
  const card = lastBlock(page, 'calendar');
  await expect(card.locator('.blk-event')).toHaveCount(3);
  await expect(card).toContainText('Frei ab 15:30');
  await both(page, 'kalender-termine');
  await dropCalendarRules(request);
});

test('kalender: Ablehnen heißt, es wird nichts gelesen @step7', async ({ request, page }) => {
  await dropCalendarRules(request);
  expect((await askRule(request)).status()).toBe(201);
  await fresh(request);
  await openChat(page);
  const run = runAsOrbi(request, [askCalendar, orbiCall('say', { text: 'Ich habe deinen Kalender nicht gelesen. Nenn mir die Termine gern selbst.', final: true }), 'echo END'].join('\n'));
  const ask = page.locator('.approval-card[data-message-id]').last();
  await expect(ask.locator('[data-approval="deny"]')).toBeVisible({ timeout: 20000 });
  await ask.locator('[data-approval="deny"]').click();
  const out = await run;
  expect(out).toMatch(/"status":"denied".* HTTP=200/);
  await expect(page.locator('#chatColumn')).toContainText('nicht gelesen');
  expect(await page.locator('.blk--calendar').count()).toBe(0);
  await both(page, 'kalender-nicht-erlaubt');
  await dropCalendarRules(request);
});

test('kalender: Immer erlauben merkt sich die Antwort @step7', async ({ request, page }) => {
  await dropCalendarRules(request);
  expect((await askRule(request)).status()).toBe(201);
  await fresh(request);
  await openChat(page);
  const run = runAsOrbi(request, [askCalendar, 'echo END'].join('\n'));
  const always = page.locator('.approval-card[data-message-id]').last().locator('[data-approval="always"]');
  await expect(always).toBeVisible({ timeout: 20000 });
  await always.click();
  expect(await run).toMatch(/"status":"allowed".* HTTP=200/);
  const rules = await (await request.get('/api/approval-rules')).json();
  expect(rules.some(rule => rule.reason === 'kalender' && rule.mode === 'allow')).toBe(true);
  // The latest choice wins: the newer "Immer erlauben" lifts the "Erst fragen" rule, none is deleted by hand.
  // The next read needs no card.
  const before = (await messages(request)).filter(m => m.card?.kind === 'approval' || m.card?.reason === 'kalender').length;
  const again = await runAsOrbi(request, [askCalendar, 'echo END'].join('\n'));
  expect(again).toMatch(/"status":"allowed".* HTTP=200/);
  expect((await messages(request)).filter(m => m.card?.kind === 'approval' || m.card?.reason === 'kalender').length).toBe(before);
  await dropCalendarRules(request);
  await request.post('/api/approval-rules', { data: { reason: 'kalender', mode: 'ask' } });
  await dropCalendarRules(request);
});

// ---------------------------------------------------------------- map
test('map: das Bild vom Server, Pins im Bild, Karten-Link @step7', async ({ request, page }) => {
  const violations = noViolations(page);
  await fresh(request);
  const map = { type: 'map', title: 'Alfama', items: [{ name: 'Antú Alfama', lat: 38.7109, lon: -9.1289, note: 'Essen' }, { name: 'Taberna Sal Grosso', lat: 38.7118, lon: -9.1303 }, { name: 'Casa Alfama', lat: 38.7121, lon: -9.1303, note: 'Hotel' }] };
  const out = await runAsOrbi(request, [orbiCall('show', { card: map, text: 'Drei Orte in der Alfama, alle zu Fuß erreichbar.' }), 'echo END'].join('\n'));
  expect(out).toMatch(/"shown":true.* HTTP=200/);
  await openChat(page);
  const card = lastBlock(page, 'map');
  await expect(card.locator('.mv-pin')).toHaveCount(3);
  const inside = await card.locator('.mv').evaluate(map => { const m = map.getBoundingClientRect(); return [...map.querySelectorAll('.mv-pin')].every(p => { const r = p.getBoundingClientRect(); return r.left > m.left && r.right < m.right && r.top > m.top && r.bottom < m.bottom; }); });
  expect(inside).toBe(true);
  await expect.poll(() => card.locator('.mv-img').evaluate(i => i.complete && i.naturalWidth > 0)).toBe(true);
  const credit = card.locator('.mv-credit');
  await expect(credit).toContainText('© OpenStreetMap');
  await expect(credit).toHaveAttribute('href', 'https://www.openstreetmap.org/copyright');
  await both(page, 'map', card);
  expect(violations).toEqual([]);
});

test('map picture: an SVG without scripts, the data from the disk the second time, the user hidden @step7', async ({ request }) => {
  // Well away from the Alfama of the test above: its data is on the disk already.
  const at = (extra = '') => `/api/map?lat=38.71&lon=${(-10 - (Date.now() % 1000) / 100).toFixed(2)}&z=15&w=560&h=360${extra}`;
  const url = at('&covered=10,10,140,132');
  const before = LOCAL ? (await hits(request)).tiles : 0;
  const map = await request.get(url);
  expect(map.status()).toBe(200);
  expect(map.headers()['content-type']).toBe('image/svg+xml');
  expect(map.headers()['cache-control']).toMatch(/max-age=\d+/);
  expect(map.headers()['content-security-policy']).toContain("default-src 'none'");
  const svg = await map.text();
  expect(svg).toMatch(/^<svg [^>]*width="560" height="360"/);
  expect(svg).not.toMatch(/<script|onload|href="http/);
  if (LOCAL) {
    expect(svg).toContain('Rua Direita');
    const asked = (await hits(request)).tiles;
    expect(asked).toBeGreaterThan(before); // the server really talks to the fake, never to the internet
    expect((await request.get(`${url}&theme=dark`)).status()).toBe(200);
    expect((await hits(request)).tiles).toBe(asked);
    // The fake saw the project's User-Agent and nothing else (no cookie of the user's session reaches it).
    for (const agent of (await hits(request)).userAgents) expect(agent).toMatch(/^OrbitBot\/[\d.]+( \(\+https:\/\/[^\s@)]+\))?$/);
  }
  for (const bad of ['lat=91&lon=0&z=5&w=560&h=360', 'lat=1&lon=0&z=25&w=560&h=360', 'lat=1&lon=0&z=5&w=9000&h=360', 'lat=NaN&lon=0&z=5&w=560&h=360']) {
    const answer = await request.get(`/api/map?${bad}`);
    expect(answer.status(), bad).toBe(400);
    expect((await answer.json()).code).toBe('map_out_of_range');
  }
});
