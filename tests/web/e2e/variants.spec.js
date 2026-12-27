import { mkdirSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { expect, test } from '@playwright/test';
import { orbiCall, runAsOrbi } from './helpers/orbi.js';

// Products with something to choose: the rebuilt shop pages (fixtures/shop-pages) are read by the real `botctl product`
// script at a made-up shop address, the real server makes the card of it, and the real chat draws, chooses and buys.
// No shop is called. VARIANT_SHOTS=<folder> keeps proof pictures, else they go to the test's output folder.
const fixture = name => readFileSync(resolve('tests/web/fixtures/shop-pages', `${name}.html`), 'utf8');
const reader = readFileSync(resolve('crates/server/src/bin/botctl/product.js'), 'utf8');
const shot = (name, theme) => {
  const folder = process.env.VARIANT_SHOTS || test.info().outputPath('shots');
  mkdirSync(folder, { recursive: true });
  return join(folder, `${name}-${theme}.png`);
};
const PAGES = {
  headphones: 'https://shop.example/p/kopfhoerer?variant=Wei%C3%9F', shirt: 'https://shop.example/p/shirt',
  phone: 'https://shop.example/p/phone', plain: 'https://shop.example/p/tasse', hostile: 'https://shop.example/p/kaputt',
};
const HEX = { Weiß: '#d8d5cc', Schwarz: '#1c1c1e', Blau: '#3563b5', shirt: '#e9e6df', phone: '#5b5e63', plain: '#c8553d' };

test.describe.configure({ mode: 'serial' });
let bot;
const art = {}; // name → attachment id of a drawn picture
const messages = async request => (await (await request.get(`/api/bots/${bot.id}/messages`)).json());
const cartOf = async request => (await (await request.get(`/api/bots/${bot.id}/cart`)).json()).items;

/** What `botctl product` says about the fixture at its address. */
async function readShop(page, name) {
  await page.route(PAGES[name], route => route.fulfill({ contentType: 'text/html; charset=utf-8', body: fixture(name) }));
  await page.goto(PAGES[name]);
  const read = JSON.parse(await page.evaluate(reader));
  await page.unroute(PAGES[name]);
  return { ...read, asked: PAGES[name] };
}

/** A product picture drawn for the test: headphones, a shirt, a phone, a cup. */
async function draw(page, request, name, kind) {
  await page.setContent('<canvas width="600" height="600"></canvas>');
  const data = await page.evaluate(([color, kind]) => {
    const pen = document.querySelector('canvas').getContext('2d');
    pen.fillStyle = '#fff'; pen.fillRect(0, 0, 600, 600);
    pen.fillStyle = color; pen.strokeStyle = color; pen.lineWidth = 34; pen.lineCap = 'round';
    const box = (x, y, w, h, r) => { pen.beginPath(); pen.roundRect(x, y, w, h, r); pen.fill(); };
    if (kind === 'headphones') { pen.beginPath(); pen.arc(300, 300, 170, Math.PI, 0); pen.stroke(); box(95, 270, 100, 180, 48); box(405, 270, 100, 180, 48); }
    else if (kind === 'shirt') { pen.beginPath(); for (const [x, y] of [[210, 100], [390, 100], [520, 190], [465, 270], [405, 235], [405, 500], [195, 500], [195, 235], [135, 270], [80, 190]]) pen.lineTo(x, y); pen.fill(); pen.lineWidth = 3; pen.strokeStyle = '#bbb'; pen.stroke(); }
    else if (kind === 'phone') { box(185, 70, 230, 460, 42); pen.fillStyle = '#aab3c5'; box(200, 88, 200, 424, 30); }
    else { box(180, 190, 200, 240, 30); pen.beginPath(); pen.arc(390, 305, 60, -1.4, 1.4); pen.stroke(); }
    return document.querySelector('canvas').toDataURL('image/png').split(',')[1];
  }, [HEX[name], kind]);
  const upload = await request.post(`/api/bots/${bot.id}/attachments?name=${encodeURIComponent(kind)}.png`, { headers: { 'content-type': 'image/png' }, data: Buffer.from(data, 'base64') });
  expect(upload.ok()).toBeTruthy();
  art[name] = (await upload.json()).id;
}

/** The made-up shop has no pictures the server could fetch: the headphones' colors get the drawn ones on their way to the app. */
async function withPictures(page) {
  await page.route(/\/api\/bots\/[^/]+\/messages(\?|$)/, async route => {
    if (route.request().method() !== 'GET') return route.fallback();
    const response = await route.fetch(), list = await response.json();
    for (const message of Array.isArray(list) ? list : []) {
      for (const item of message.card?.type === 'products' ? message.card.items : []) {
        const colors = item.options?.[0]?.values;
        if (item.name.startsWith('Tune')) for (const v of item.variants) v.image = `attachment:${art[colors[v.pick[0]]]}`;
      }
    }
    await route.fulfill({ response, json: list });
  });
}

async function openChat(page, theme = 'dark') {
  await page.request.put('/api/settings', { data: { theme } });
  await page.emulateMedia({ colorScheme: theme, reducedMotion: 'reduce' });
  await withPictures(page);
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
}
const openProduct = async (page, name) => {
  await page.locator('.blk--products').last().locator('.blk-prod__open', { hasText: name }).click();
  await expect(page.locator('.pw .pw-name')).toContainText(name);
  return page.locator('.pw');
};

test.beforeAll(async ({ request, browser }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  [bot] = await (await request.get('/api/bots')).json();
  await request.post(`/api/bots/${bot.id}/pause`, { data: { paused: false } });
  await request.delete(`/api/bots/${bot.id}/cart`);
  const page = await browser.newPage();
  for (const color of ['Weiß', 'Schwarz', 'Blau']) await draw(page, request, color, 'headphones');
  for (const name of ['shirt', 'phone', 'plain']) await draw(page, request, name, name);
  const pages = [];
  for (const name of Object.keys(PAGES)) pages.push(await readShop(page, name));
  await page.close();
  const item = (name, page, image, more = {}) => ({ name, url: PAGES[page], image: `attachment:${art[image]}`, shop: 'Musterladen', price: '8,90 €', ...more });
  const items = [
    // Price and shop are what the page says; the Orbi only names the product and what was asked for.
    item('Tune 730BT Kopfhörer', 'headphones', 'Weiß', { price: '57,99 €', was: '79,99 €' }),
    item('T-Shirt Basic', 'shirt', 'shirt', { price: '19,99 €', variant: 'Weiß' }),
    item('Pixelon 9 Smartphone', 'phone', 'phone', { price: '499,00 €' }),
    item('Keramiktasse 350 ml', 'plain', 'plain'),
    item('Kaputt', 'hostile', 'plain', { options: [{ name: 'Erfunden', values: ['a', 'b'] }] }),
  ];
  const out = await runAsOrbi(request, [orbiCall('products', { pages }), orbiCall('show', { card: { type: 'products', items }, text: 'Hier sind fünf.' }), 'echo END'].join('\n'));
  expect(out).toMatch(/"shown":true.* HTTP=200/);
  const card = (await messages(request)).filter(m => m.card?.type === 'products').at(-1).card;
  expect(card.items.map(i => i.options?.map(o => o.values.length))).toEqual([[3], [3, 6], [2, 3], undefined, undefined]);
});

test.afterAll(async ({ request }) => {
  await request.put('/api/settings', { data: { theme: 'system' } });
  await request.delete(`/api/bots/${bot.id}/cart`);
  await expect.poll(async () => (await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).working, { timeout: 60000 }).toBeFalsy();
  await request.delete(`/api/bots/${bot.id}/messages`);
});

test('choosing a color changes picture, price and link; sold out cannot be bought', async ({ page, request }) => {
  const problems = [];
  // Playwright's own style for a screenshot is refused in WebKit: not a problem of the app.
  let shooting = false;
  const picture = async name => { shooting = true; await page.screenshot({ path: shot(name, 'dark') }); shooting = false; };
  page.on('console', m => { if (!shooting && /Content Security Policy|Refused to/.test(m.text())) problems.push(m.text()); });
  page.on('pageerror', error => problems.push(error.message));
  await openChat(page);
  await expect(page.locator('.blk--products').last().locator('.prod-more')).toHaveText(['3 Farben', '3 Farben', '2 Farben']);
  await picture('karte');
  const view = await openProduct(page, 'Tune 730BT');
  await expect(view.getByRole('radiogroup', { name: 'Farbe' })).toBeVisible();
  await expect(view.getByRole('radio', { name: 'Weiß' })).toHaveAttribute('aria-checked', 'true');
  await expect(view.locator('.pw-price')).toContainText('57,99 €');
  await expect(view.getByRole('radio', { name: 'Schwarz, ausverkauft' })).toHaveClass(/is-out/);
  await picture('kopfhoerer');

  // The keyboard goes from one color to the next and chooses it.
  await view.getByRole('radio', { name: 'Weiß' }).focus();
  await page.keyboard.press('ArrowRight');
  await expect(view.getByRole('radio', { name: 'Schwarz, ausverkauft' })).toHaveAttribute('aria-checked', 'true');
  await expect(view.locator('.pw-price')).toContainText('55,00 €');
  await expect(view.locator('[data-act="buy"]')).toBeDisabled();
  await expect(view.locator('[data-act="cart"]')).toHaveText('Ausverkauft');
  await expect(view.locator('.blk-gal__img, .blk-gal__slide img').first()).toHaveAttribute('src', `/api/attachments/${art.Schwarz}`);
  await page.keyboard.press('ArrowRight');
  await expect(view.getByRole('radio', { name: 'Blau' })).toBeFocused();
  await expect(view.locator('.pw-price')).toContainText('64,49 €');
  await expect(view.locator('a.pw-shop')).toHaveAttribute('href', 'https://shop.example/p/kopfhoerer?variant=Blau');
  await view.locator('[data-act="cart"]').click();
  await expect.poll(async () => (await cartOf(request)).map(i => [i.variant, i.unitCents, i.url])).toEqual([['Blau', 6449, 'https://shop.example/p/kopfhoerer?variant=Blau']]);
  await expect(view.locator('.pw-put')).toHaveAttribute('data-on', 'true');
  // Back on white there is none in the cart yet.
  await view.getByRole('radio', { name: 'Weiß' }).click();
  await expect(view.locator('.pw-put')).toHaveAttribute('data-on', 'false');
  expect(problems).toEqual([]);
});

test('a missing size leads to the choice; then cart and message name the variant', async ({ page, request }) => {
  await openChat(page);
  const view = await openProduct(page, 'T-Shirt Basic');
  await expect(view.getByRole('radio', { name: 'Weiß' })).toHaveAttribute('aria-checked', 'true');
  await expect(view.getByRole('radiogroup', { name: 'Größe' }).getByRole('radio')).toHaveText(['XS', 'S', 'M', 'L', 'XL', 'XXL']);
  const before = (await cartOf(request)).length;
  await view.locator('[data-act="cart"]').click();
  await expect(view.locator('.pw-option__ask')).toHaveText('Bitte wählen');
  await expect(view.getByRole('radiogroup', { name: 'Größe' }).getByRole('radio').first()).toBeFocused();
  await view.locator('[data-act="buy"]').click();
  await expect(view).toBeVisible();
  expect(await cartOf(request)).toHaveLength(before);
  await view.getByRole('radio', { name: 'L', exact: true }).click();
  await view.locator('[data-act="cart"]').click();
  await expect.poll(async () => (await cartOf(request)).at(-1)?.variant).toBe('Weiß · L');
  await view.getByRole('radio', { name: 'XXL' }).click();
  await expect(view.locator('.pw-price')).toContainText('24,99 €');
  // Blue has no XXL: the size is to be chosen anew.
  await view.getByRole('radio', { name: 'Blau' }).click();
  await expect(view.getByRole('radio', { name: 'XXL, nicht in dieser Kombination' })).toHaveClass(/is-none/);
  await view.getByRole('radio', { name: 'M', exact: true }).click();
  await page.screenshot({ path: shot('shirt', 'dark') });
  await view.locator('[data-act="buy"]').click();
  await expect.poll(async () => (await messages(request)).filter(m => m.role === 'user').at(-1)?.text)
    .toBe('Kauf T-Shirt Basic (Farbe: Blau, Größe: M) bei Musterladen für 19,99 €: https://shop.example/p/shirt?variant=Blau-M');
});

test('storage changes the price; without choices nothing stands there', async ({ page }) => {
  await openChat(page);
  const view = await openProduct(page, 'Pixelon 9');
  await expect(view.getByRole('radiogroup', { name: 'Speicher' }).getByRole('radio')).toHaveText(['128 GB', '256 GB', '1 TB']);
  await view.getByRole('radio', { name: 'Graphit' }).click();
  await expect(view.locator('.pw-price')).toContainText('ab 499,00 €');
  await view.getByRole('radio', { name: '1 TB' }).click();
  await expect(view.locator('.pw-price')).toContainText('899,00 €');
  await page.screenshot({ path: shot('handy-speicher', 'dark') });
  for (const name of ['Keramiktasse', 'Kaputt']) {
    await view.locator('.pw-mini', { hasText: name }).click();
    await expect(view.locator('.pw-name')).toContainText(name);
    await expect(view.locator('.pw-vary, .pw-option')).toHaveCount(0);
  }
  await page.keyboard.press('Escape');
});

test('light, and at phone width', async ({ page }) => {
  await openChat(page, 'light');
  await page.screenshot({ path: shot('karte', 'light') });
  const view = await openProduct(page, 'Tune 730BT');
  await page.screenshot({ path: shot('kopfhoerer', 'light') });
  await view.locator('.pw-mini', { hasText: 'T-Shirt' }).click();
  await view.locator('[data-act="cart"]').click();
  await expect(view.locator('.pw-option__ask')).toBeVisible();
  await page.screenshot({ path: shot('shirt-bitte-waehlen', 'light') });
  await page.setViewportSize({ width: 390, height: 844 });
  await view.locator('.pw-option').first().scrollIntoViewIfNeeded();
  await page.screenshot({ path: shot('handybreite', 'light') });
  await page.request.put('/api/settings', { data: { theme: 'dark' } });
  await page.emulateMedia({ colorScheme: 'dark', reducedMotion: 'reduce' });
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  await page.screenshot({ path: shot('handybreite', 'dark') });
  expect(await view.locator('.pw-body').evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
});
