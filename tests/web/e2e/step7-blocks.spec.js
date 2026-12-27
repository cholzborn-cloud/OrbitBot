import { mkdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { expect, test } from '@playwright/test';
import { orbiCall, readPages, runAsOrbi, runInGroup } from './helpers/orbi.js';
import { existsSync, mkdirSync as mkdirOrbi, remote, writeFileSync } from './helpers/remote.js';

// Block cards of step 7 (ADR 29): an Orbi shows a card with `botctl show` (POST /api/orbi/show), the real chat draws it.
// The Orbi is the fake `claude` running a script (helpers/orbi.js); the card's picture is a file of this Orbi.
// Proof screenshots go to STEP7_SHOTS/{light,dark}/ when it is set (the folder is gitignored), else into the test's output folder.
const shot = (theme, name) => {
  if (!process.env.STEP7_SHOTS) return test.info().outputPath(`${theme}-${name}`);
  mkdirSync(join(process.env.STEP7_SHOTS, theme), { recursive: true });
  return join(process.env.STEP7_SHOTS, theme, name);
};
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==', 'base64');

test.describe.configure({ mode: 'serial' });

let bot, image;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  [bot] = await (await request.get('/api/bots')).json();
  const upload = await request.post(`/api/bots/${bot.id}/attachments?name=schuh.png`, { headers: { 'content-type': 'image/png' }, data: PNG });
  expect(upload.ok()).toBeTruthy();
  image = (await upload.json()).id;
});
test.afterAll(async ({ request }) => {
  await request.put('/api/settings', { data: { theme: 'system' } });
  // The English message goes too: it would turn the cards of the next spec in this chat English.
  await expect.poll(async () => (await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).working, { timeout: 60000 }).toBeFalsy();
  expect((await request.delete(`/api/bots/${bot.id}/messages`)).status()).toBe(200);
});

const product = (name, shop, price) => ({ name, shop, color: '#d6001c', price, image: `attachment:${image}`, note: 'Fällt normal aus.' });
const products = () => ({ type: 'products', items: [product('Gel-Nimbus 26', 'Otto', '109,95 €'), product('Ghost 16', 'Zalando', '114,99 €')] });
const messages = async request => (await (await request.get(`/api/bots/${bot.id}/messages`)).json());
const blocks = list => list.filter(m => m.card?.kind === 'block' || m.card?.kind === 'line');

async function openChat(page) {
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
}

test('an Orbi shows a product row @step7', async ({ request, page }) => {
  const violations = [];
  page.on('console', m => { if (/Content Security Policy|Refused to/.test(m.text())) violations.push(m.text()); });
  const out = await runAsOrbi(request, [orbiCall('show', { card: products(), text: 'Diese zwei passen gut. Mein Tipp ist der Gel-Nimbus.' }), 'echo END'].join('\n'));
  expect(out).toMatch(/"shown":true.* HTTP=200/);
  const card = blocks(await messages(request)).at(-1);
  expect(card.card).toMatchObject({ kind: 'block', v: 1, type: 'products', rev: 1 });
  await openChat(page);
  const row = page.locator('.blk--products').last();
  await expect(row.locator('.blk-prod')).toHaveCount(2);
  await expect(row.locator('.blk-prod__img img, img.blk-prod__img').first()).toHaveAttribute('src', `/api/attachments/${image}`);
  await expect(row.locator('.blk-fav').first()).toBeVisible();
  // Otto is a known brand: its real logo (core/brand-marks.js) instead of the letter on the card's colour.
  await expect(row.locator('.blk-fav.brand-logo svg path').first()).toHaveAttribute('fill', '#D4021D');
  // The whole tile is the button; "Kaufen" is in its window.
  await row.locator('.blk-prod__open').first().click();
  await page.locator('.blk-dialog [data-act="buy"]').click();
  // "Kaufen" sends at once (ADR 31); the pay card is the money approval.
  await expect.poll(async () => (await messages(request)).filter(m => m.role === 'user' && /^Kauf Gel-Nimbus 26 bei Otto für .+€$/.test(m.text)).length).toBe(1);
  await expect(page.locator('.blk-dialog'), 'the window closes once it is sent').toHaveCount(0);
  await row.locator('.blk-prod__open').first().click();
  await expect(page.locator('.blk-dialog')).toBeVisible();
  await expect(page.locator('.blk-dialog')).toContainText('Gel-Nimbus 26');
  await page.keyboard.press('Escape');
  expect(violations).toEqual([]);
});

test('a bad block is refused @step7', async ({ request }) => {
  const before = (await messages(request)).length, cardsBefore = blocks(await messages(request)).length;
  const noPrice = { type: 'products', items: [{ name: 'A', shop: 'Otto', image: `attachment:${image}` }] };
  const foreign = { type: 'products', items: [{ ...product('A', 'Otto', '1 €'), image: 'attachment:nicht-meins' }] };
  const handler = { type: 'products', items: [{ ...product('A', 'Otto', '1 €'), onclick: 'x' }] };
  const out = await runAsOrbi(request, [
    orbiCall('show', { card: noPrice, text: 'Hier.' }),
    orbiCall('show', { card: foreign, text: 'Hier.' }), orbiCall('show', { card: handler, text: 'Hier.' }),
    orbiCall('show', { card: { type: 'carousel' }, text: 'Hier.' }), orbiCall('show', { card: products() }),
    'echo END',
  ].join('\n'));
  expect(out.match(/"code":"card_invalid".* HTTP=400/g)).toHaveLength(4);
  expect(out.match(/"code":"card_image_not_attachment".* HTTP=400/g)).toHaveLength(1);
  expect(out).toContain('items[0].price fehlt');
  expect(out).not.toContain('HTTP=200');
  // The turn itself ends with its closing text; no card came with it.
  const after = await messages(request);
  expect(blocks(after)).toHaveLength(cardsBefore);
  expect(after.length - before).toBeLessThanOrEqual(3);
});

// A picture may be a web link now (2026-12-14): the server fetches it into an attachment of the Orbi. One it may not
// fetch (a private address here, so no network is needed) is left out and the card is still shown, with a placeholder.
test('a picture link the server cannot fetch is left out @step7', async ({ request, page }) => {
  const card = { type: 'products', items: [{ name: 'Linkbild', shop: 'Otto', price: '1 €', image: 'https://127.0.0.1/a.png', url: 'https://127.0.0.1/p' }] };
  // Nobody has opened its page: refused, with the way to do it. Then it is read, and the card is shown.
  const out = await runAsOrbi(request, [orbiCall('show', { card, text: 'Hier.' }), readPages(card), orbiCall('show', { card, text: 'Hier.' }), 'echo END'].join('\n'));
  expect(out).toMatch(/card_products_unread.*botctl product.* HTTP=400/);
  expect(out).toMatch(/"shown":true.* HTTP=200/);
  const saved = blocks(await messages(request)).findLast(m => m.card.type === 'products' && m.card.items[0].name === 'Linkbild');
  expect(saved.card.items[0].image).toBeUndefined();
  await openChat(page);
  const tile = page.locator('.blk--products').last().locator('.blk-prod').first();
  await expect(page.locator('.blk--products').last().locator('.prod-ph')).toHaveCount(0); // no empty picture box
  await expect(tile.locator('.blk-logo')).toBeVisible();
});

// Runs in every browser project (the Mac app is WebKit): the picture fills the map, the pins stand in it, the large view opens.
test('a map card shows its places and opens a large view @step7', async ({ request, page }) => {
  const card = { type: 'map', title: 'Miami', items: [{ name: "Joe's Stone Crab", lat: 25.7687, lon: -80.1352 }, { name: 'Wynwood Walls', lat: 25.801, lon: -80.1994 }] };
  const out = await runAsOrbi(request, [orbiCall('show', { card, text: 'Hier sind beide.' }), 'echo END'].join('\n'));
  expect(out).toMatch(/"shown":true.* HTTP=200/);
  await openChat(page);
  const map = page.locator('.blk--map').last();
  await expect(map.locator('.mv-pin')).toHaveText(['1', '2']);
  await expect.poll(() => map.locator('.mv-img').evaluate(i => { const r = i.getBoundingClientRect(), m = i.closest('.mv').getBoundingClientRect(); return i.naturalWidth > 0 && Math.round(r.width - m.width) === 0 && Math.round(r.height - m.height) === 0; })).toBe(true);
  for (const pin of await map.locator('.mv-pin').all()) await expect(pin).toBeInViewport();
  await map.getByRole('button', { name: 'Miami groß ansehen' }).click();
  const big = page.locator('.modal .mw');
  await expect(big).toBeVisible();
  await expect(big.locator('.mv-pin')).toHaveCount(2);
  await expect.poll(() => big.locator('canvas.mv-shot').last().evaluate(c => c.getContext('2d').getImageData(c.width >> 1, c.height >> 1, 1, 1).data[3] > 0)).toBe(true);
  await page.screenshot({ path: shot(test.info().project.name, 'map-big.png') });
  await page.keyboard.press('Escape');
  await expect(big).toHaveCount(0);
});

test('a reserved type is refused @step7', async ({ request }) => {
  const cart = { type: 'cart', items: [{ name: 'Socken', shop: 'Otto', amount: 14.99 }] };
  const order = { type: 'order', shop: 'Otto', domain: 'otto.de', color: '#d6001c', status: 'Bestellt', items: 'Schuhe', no: '1-2' };
  const out = await runAsOrbi(request, [orbiCall('show', { card: cart, text: 'Hier.' }), orbiCall('show', { card: order, text: 'Hier.' }), 'echo END'].join('\n'));
  expect(out.match(/"code":"card_kind_reserved".* HTTP=403/g)).toHaveLength(2);
  expect(blocks(await messages(request)).filter(m => m.card.type === 'cart' && m.card.items?.[0]?.name === 'Socken' || m.card.type === 'order' && m.card.no === '1-2')).toHaveLength(0); // only this test's cards: an earlier test's real order block may be in the chat
});

test('a status line renders as a system line @step7', async ({ request, page }) => {
  const line = { type: 'line', icon: 'clock', title: 'Routine erstellt', text: 'Antwort auf Schul-Mails' };
  const out = await runAsOrbi(request, [orbiCall('show', { card: line }), 'echo END'].join('\n'));
  expect(out).toMatch(/"shown":true.* HTTP=200/);
  const saved = blocks(await messages(request)).findLast(m => m.card.kind === 'line');
  expect(saved.card).toEqual({ kind: 'line', icon: 'clock', title: 'Routine erstellt', text: 'Antwort auf Schul-Mails' });
  // A line is no answer: the closing text of the turn (the fake claude says "brain-done") is still posted after it.
  const closing = (await messages(request)).findLast(m => m.text === 'brain-done');
  expect(closing, 'the closing text after a status line').toBeTruthy();
  expect(closing.id).toBeGreaterThan(saved.id);
  await openChat(page);
  const row = page.locator('.chat-system', { hasText: 'Routine erstellt' }).last();
  await expect(row).toContainText('Antwort auf Schul-Mails');
  await expect(page.locator('.blk', { hasText: 'Routine erstellt' })).toHaveCount(0);
});

for (const theme of ['light', 'dark']) {
  test(`a map block is drawn (${theme}) @step7`, async ({ request, page }) => {
    await request.put('/api/settings', { data: { theme } });
    const map = { type: 'map', title: 'Alfama', items: [{ name: 'Antú Alfama', lat: 38.7118, lon: -9.1303, note: 'Essen' }, { name: 'Museu do Fado', lat: 38.7109, lon: -9.1289 }] };
    const out = await runAsOrbi(request, [orbiCall('show', { card: map, text: 'Zwei Orte in der Alfama.' }), 'echo END'].join('\n'));
    expect(out).toMatch(/"shown":true.* HTTP=200/);
    await openChat(page);
    const card = page.locator('.blk--map').last();
    await expect(card).toContainText('Museu do Fado');
    await page.waitForTimeout(600); // the feed redraws once after load; shoot after it settles
    await page.locator('.blk--map').last().screenshot({ path: shot(theme, 'blocks-map.png') });
  });
}

// Weather and places use the token colours (no fixed white, blue or black); proof shots in both themes.
for (const theme of ['light', 'dark']) {
  test(`weather and places follow the theme (${theme}) @step7`, async ({ request, page }) => {
    await request.put('/api/settings', { data: { theme } });
    const weather = { type: 'weather', city: 'München', icon: 'cloud', temp: 0, cond: 'Bewölkt', feels: -1, hi: 2, lo: -4, wind: '9 km/h', humid: '92 %', at: '22:41', hours: [['Jetzt', 'cloud', 0], ['23', 'snow', -1]], days: [{ day: 'Heute', icon: 'snow', pct: 70, lo: -4, hi: 2 }, { day: 'Do.', icon: 'sun', pct: 0, lo: -6, hi: 4 }] };
    const places = { type: 'places', items: [{ name: 'Taberna Sal Grosso', image: `attachment:${image}`, open: true, hours: 'Schließt um 23:00', kind: 'Essen & Trinken', price: '€€', address: 'Calçada do Forte 22', rating: 4.8, table: true }] };
    for (const [card, text] of [[weather, 'Heute bewölkt.'], [places, 'Ein Tipp in der Alfama.']]) {
      const out = await runAsOrbi(request, [orbiCall('show', { card, text }), 'echo END'].join('\n'));
      expect(out).toMatch(/"shown":true.* HTTP=200/);
    }
    await openChat(page);
    await expect(page.locator('.blk--places').last()).toContainText('Taberna Sal Grosso');
    await page.waitForTimeout(600);
    await page.locator('.blk--weather').last().screenshot({ path: shot(theme, 'blocks-weather.png') });
    await page.locator('.blk--places').last().screenshot({ path: shot(theme, 'blocks-places.png') });
  });
}

// Two result cards of one request stay two cards (live test: the hotel card replaced the flight card). The calendar
// draws a long time next to the title and a reminder's time once; proof shots in both themes.
for (const theme of ['light', 'dark']) {
  test(`two cards of one request both stay; the calendar reads cleanly (${theme}) @step7`, async ({ request, page }) => {
    await request.put('/api/settings', { data: { theme } });
    const day = { type: 'calendar', items: [
      { date: '2026-12-18', from: 'ganztägig', title: 'Präsentation', color: '#3b82f6' },
      { date: '2026-12-18', from: '07:30', to: '07:30', title: 'Blumen gießen', color: '#22c55e' },
      { date: '2026-12-18', from: '09:00', to: '10:30', title: 'Mathe', where: 'Raum 204', color: '#f59e0b' },
    ] };
    const map = { type: 'map', title: 'Schule', items: [{ name: 'Gymnasium', lat: 48.137, lon: 11.575 }] };
    const out = await runAsOrbi(request, [orbiCall('show', { card: day, text: 'Morgen ist die Präsentation.' }), orbiCall('show', { card: map, text: 'So kommst du hin.' }), 'echo END'].join('\n'));
    expect(out.match(/"shown":true.* HTTP=200/g)).toHaveLength(2);
    // Both cards sit in one message, in order (many cards per message, 2026-12-10).
    const last = (await messages(request)).filter(m => m.card?.kind === 'stack').at(-1);
    expect(last.card.cards.map(c => c.type)).toEqual(['calendar', 'map']);
    await openChat(page);
    const card = page.locator('.blk--calendar').last();
    await expect(card.locator('.blk-event__time').nth(1)).toHaveText('07:30');
    const [time, title] = await card.locator('.blk-event').first().evaluate(row => {
      const range = document.createRange();
      range.selectNodeContents(row.querySelector('.blk-event__time'));
      return [range.getBoundingClientRect().right, row.querySelector('b').getBoundingClientRect().left];
    });
    expect(time).toBeLessThanOrEqual(title);
    await page.waitForTimeout(600);
    await card.screenshot({ path: shot(theme, 'blocks-calendar.png') });
  });
}

// Five cards for five days filled the chat (2026-12-21). However the Orbi sends its days, the user sees one card with pages.
test('all appointments of an answer are one card with pages, also at the end of the chat @step7', async ({ request, page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  const day = (date, ...titles) => ({ type: 'calendar', items: titles.map(title => ({ date, title, color: '#ab74e0' })) });
  const cards = [day('2026-12-18', 'Chorprobe'), day('2026-12-16', 'Training'), day('2026-12-11', 'Elternabend', 'Kinoabend')];
  const refused = await runAsOrbi(request, [orbiCall('show', { card: { type: 'calendar', day: 'Fr., 18. Dez.', items: [{ from: '08:00', title: 'Mathe' }] }, text: 'Dein Freitag.' }), 'echo END'].join('\n'));
  expect(refused).toMatch(/eine einzige Karte.* HTTP=400/);
  const out = await runAsOrbi(request, [orbiCall('show', { cards, text: 'Das waren deine letzten Termine.' }), orbiCall('show', { card: day('2026-12-08', 'Werkstatt') }), 'echo END'].join('\n'));
  expect(out.match(/"shown":true.* HTTP=200/g)).toHaveLength(2);
  const last = (await messages(request)).filter(m => m.card).at(-1);
  await openChat(page);
  const card = page.locator(`.blk--calendar[data-message-id="${last.id}"]`);
  await expect(card).toHaveCount(1);
  await expect(card.locator('.blk-pages__count')).toHaveText('2/2');
  await expect(card.locator('.blk-event__box b')).toHaveText(['Training', 'Chorprobe']);
  await card.getByRole('button', { name: 'Vorige Woche' }).click();
  await expect(card.locator('.blk-event__box b')).toHaveText(['Werkstatt', 'Elternabend', 'Kinoabend']);
  await expect(card.locator('.is-leaving')).toHaveCount(0);
  // The longer page stays above the input bar.
  const bottom = async locator => { const box = await locator.boundingBox(); return box.y + box.height; };
  await expect.poll(async () => (await bottom(card)) <= (await page.locator('#chatComposer').boundingBox()).y + 1).toBe(true);
  await card.getByRole('button', { name: /Freitag, 11/ }).click();
  await expect(card.locator('.blk-event__box b')).toHaveText(['Elternabend', 'Kinoabend']);
  await page.waitForTimeout(500);
  await card.screenshot({ path: shot('dark', 'blocks-calendar-pages.png') });
});

// `botctl show` itself (argument parsing, file reading): needs a built botctl (BOTCTL, or target/debug or target/release).
// On the test instance (STEP7_BOTCTL, a path on that machine) the files go into its HOME: its /tmp is private to the service.
const BOTCTL = remote() ? process.env.STEP7_BOTCTL : [process.env.BOTCTL, resolve('target/debug/botctl'), resolve('target/release/botctl')].find(path => path && existsSync(path));
const scratch = () => (remote() ? process.env.E2E_HOME : tmpdir());
test('a status line never replaces the answer of its request @step7', async ({ request }) => {
  const line = { type: 'line', icon: 'clock', title: 'Routine', text: 'Kaffeebohnen · nächster Kauf am 29. Dez.' };
  const out = await runAsOrbi(request, [orbiCall('say', { text: 'Kaffeebohnen gekauft für 12,90 EUR.', final: true }), orbiCall('show', { card: line }), 'echo END'].join('\n'));
  expect(out.match(/HTTP=200/g)).toHaveLength(2);
  expect(out).not.toContain('correction_needs_list');
  const list = await messages(request);
  const answer = list.findLast(m => m.text?.startsWith('Kaffeebohnen gekauft'));
  expect(answer.text).toBe('Kaffeebohnen gekauft für 12,90 EUR.');
  expect(answer.card).toBeFalsy();
  expect(list.findLast(m => m.card?.kind === 'line').id).toBeGreaterThan(answer.id);
});

test('botctl show uploads a file: picture without a bubble of its own @step7', async ({ request }) => {
  test.skip(!BOTCTL, 'no botctl binary built');
  const dir = join(scratch(), `step7-pic-${process.pid}`);
  mkdirOrbi(dir, { recursive: true });
  writeFileSync(join(dir, 'schuh.png'), PNG);
  const file = join(dir, 'card.json');
  writeFileSync(file, JSON.stringify({ type: 'products', items: [{ name: 'Gel-Nimbus 26', shop: 'Otto', price: '109,95 €', image: `file:${join(dir, 'schuh.png')}` }] }));
  const before = (await messages(request)).length;
  const out = await runAsOrbi(request, [`${BOTCTL} show ${file} --text "Der Gel-Nimbus ist mein Tipp."`, 'echo END'].join('\n'));
  expect(out).toContain('Karte gezeigt');
  const added = (await messages(request)).slice(before).filter(m => m.role === 'bot');
  expect(added.filter(m => m.attachments?.length), 'no loose picture bubble').toHaveLength(0);
  const card = added.findLast(m => m.card?.kind === 'block').card;
  expect(card.items[0].image).toMatch(/^attachment:[\w-]+$/);
});

test('botctl show posts a card from a file @step7', async ({ request, page }) => {
  test.skip(!BOTCTL, 'no botctl binary built');
  const file = join(scratch(), `step7-grid-${process.pid}.json`);
  writeFileSync(file, JSON.stringify({ type: 'grid', columns: ['Shop', 'Preis'], rows: [['Otto', '109,95 €'], ['Zalando', '114,99 €']] }));
  const out = await runAsOrbi(request, [`${BOTCTL} show ${file} --text "Otto ist am günstigsten."`, `${BOTCTL} show /missing.json --text "x" || true`, 'echo END'].join('\n'));
  expect(out).toContain('Karte gezeigt');
  expect(out).toContain('cannot read /missing.json');
  await openChat(page);
  const table = page.locator('.blk--grid').last();
  await expect(table).toContainText('Zalando');
  await expect(table.locator('tbody tr')).toHaveCount(2);
});

test('an unknown version shows the text and a quiet note @step7', async ({ page }) => {
  // The card is stored by the server only for a known version; a newer server can store a newer one. Simulate it in the client.
  await openChat(page);
  const html = await page.evaluate(async () => {
    const { blockHtml } = await import('/assets/core/blocks.js');
    return blockHtml({ id: 9, card: { kind: 'block', v: 2, type: 'products' } });
  });
  expect(html).toContain('Diese Karte lässt sich nicht anzeigen');
  expect(html).not.toMatch(/\sstyle=|\son\w+=/);
});

// First live user test: the app was set to German, the user wrote English, and the card said "Personen" and "Tisch anfragen".
test('the fixed words of a card follow the language the user wrote in @step7', async ({ request, page }) => {
  await request.put('/api/settings', { data: { language: 'de' } });
  const table = { type: 'table', place: 'The Harbour Table', when: 'Tue, 7:00 pm', people: 2 };
  // What the user wrote decides; the fake Orbi's own trigger ("brain-test") tells no language and keeps it.
  expect((await request.post(`/api/bots/${bot.id}/messages`, { data: { text: 'book me a table for two tonight' } })).ok()).toBeTruthy();
  await expect.poll(async () => (await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).working).toBeFalsy();
  await runAsOrbi(request, [orbiCall('show', { card: table, text: 'Here is a table.' }), 'echo END'].join('\n'));
  await openChat(page);
  const card = page.locator('.blk--table').last();
  await expect(card).toContainText('People');
  await expect(card.getByRole('button', { name: 'Request a table' })).toBeVisible();
  // A tap redraws the card and writes the request: both in the same language. The app around it stays German.
  await card.getByRole('button', { name: 'More people' }).click();
  await expect(card).toContainText('People');
  await card.getByRole('button', { name: 'Request a table' }).click();
  await expect.poll(async () => (await messages(request)).filter(m => m.role === 'user' && m.text.startsWith('Reserve a table for 3 at The Harbour Table')).length).toBe(1);
  await expect(card).toContainText('Sent');
  await expect(page.locator('#chatInput')).toHaveAttribute('placeholder', /Nachricht/);
  await card.scrollIntoViewIfNeeded();
  await page.screenshot({ path: shot('light', 'card-english-in-german-app.png') });
});

test('a card shown in a group lies under the Orbi\'s bubble there @step7', async ({ request, page }) => {
  const other = await (await request.post('/api/bots', { data: { name: 'Kartenfreund' } })).json();
  const group = await (await request.post('/api/groups', { data: { name: 'Wochenende', members: [bot.id, other.id] } })).json();
  try {
    // The new Orbi's first run would take the script: wait until it is over.
    await expect.poll(async () => (await (await request.get('/api/bots')).json()).find(b => b.id === other.id).working, { timeout: 30000 }).toBeFalsy();
    const card = { type: 'map', title: 'Wien', items: [{ name: 'Hotel Beispiel', lat: 48.2, lon: 16.37 }] };
    const out = await runInGroup(request, group.id, [orbiCall('show', { card, text: 'Mein Tipp: Hotel Beispiel.' }), 'echo END'].join('\n'));
    expect(out).toMatch(/"shown":true.* HTTP=200/);
    await page.goto(`/#group=${group.id}`);
    await expect(page.locator('#connection')).toHaveText(/Live/);
    await expect(page.locator('#chatColumn .blk--map')).toContainText('Hotel Beispiel');
    await expect(page.locator('#chatColumn')).toContainText('Mein Tipp: Hotel Beispiel.');
    await page.screenshot({ path: shot('light', 'group-card.png') });
  } finally {
    await request.delete(`/api/groups/${group.id}`);
    await request.delete(`/api/bots/${other.id}`);
  }
});
