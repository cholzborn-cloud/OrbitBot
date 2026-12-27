import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { orbiCall, runAsOrbi } from './helpers/orbi.js';

// Weather, place and product cards (step 8, maintainer 2026-12-16): an Orbi shows them with
// `botctl show`, the real chat draws them, the °F/°C switch and "Mehr anzeigen" work. Proof screenshots go to
// FORMAT_SHOTS/<theme>-<name>.png when it is set, else into the test's output folder.
const shot = (theme, name) => {
  if (!process.env.FORMAT_SHOTS) return test.info().outputPath(`${theme}-${name}`);
  mkdirSync(process.env.FORMAT_SHOTS, { recursive: true });
  return join(process.env.FORMAT_SHOTS, `${theme}-${name}`);
};
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==', 'base64');

test.describe.configure({ mode: 'serial' });

let bot, image;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  [bot] = await (await request.get('/api/bots')).json();
  const upload = await request.post(`/api/bots/${bot.id}/attachments?name=bild.png`, { headers: { 'content-type': 'image/png' }, data: PNG });
  expect(upload.ok()).toBeTruthy();
  image = (await upload.json()).id;
});
test.afterAll(async ({ request }) => { await request.put('/api/settings', { data: { theme: 'system' } }); });

const day = (name, icon, lo, hi, pct) => ({ day: name, icon, lo, hi, ...(pct ? { pct } : {}) });
const weather = () => ({
  type: 'weather', city: 'Munich', icon: 'part', temp: 6, cond: 'Teilweise bewölkt', feels: 6, hi: 10, lo: 0, wind: '4 km/h', humid: '79 %',
  at: '17:47', source: 'Apple Weather',
  hours: [['Jetzt', 'cloud', 6], ['18 Uhr', 'part', 5], ['19 Uhr', 'moon', 4], ['20 Uhr', 'part', 4], ['21 Uhr', 'part', 4], ['22 Uhr', 'cloud', 3], ['23 Uhr', 'cloud', 3], ['00 Uhr', 'cloud', 3], ['01 Uhr', 'cloud', 3], ['02 Uhr', 'cloud', 2]],
  days: [day('Heute', 'part', 0, 10), day('Do', 'cloud', 2, 9), day('Fr', 'rain', 2, 8, 46), day('Sa', 'rain', 1, 7, 40), day('So', 'rain', 2, 6, 56), day('Mo', 'cloud', 3, 7), day('Di', 'sun', 1, 8)],
});
const places = () => ({ type: 'places', source: 'Google Maps', items: [{ name: 'Breuninger', kind: 'Shopping', address: 'Sendlinger Str. 3', rating: 4.1, image: `attachment:${image}` }] });
const products = () => ({ type: 'products', items: [
  { name: 'Barbour Ashby Wachsjacke', shop: 'Zalando', price: '284,95 €', note: 'Vier Farben und viele Größen.', image: `attachment:${image}` },
  { name: 'Barbour Wachsjacke Bedale', shop: 'Barbour', price: '379,00 €', note: 'Direkt bei Barbour, als Klassiker.', image: `attachment:${image}` },
] });

async function openChat(page) {
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
}

test('weather, place and product cards draw and their controls work @step8', async ({ request, page }) => {
  // WebKit reports the style Playwright itself injects for a screenshot as a CSP violation: that one is not the app's.
  const violations = [];
  let shooting = false;
  page.on('console', m => { if (!shooting && /Content Security Policy|Refused to/.test(m.text())) violations.push(m.text()); });
  const snap = async (locator, path) => {
    shooting = true;
    try { await locator.screenshot({ path }); await page.waitForTimeout(100); } finally { shooting = false; }
  };
  const out = await runAsOrbi(request, [
    orbiCall('show', { card: weather(), text: 'Wetterkarte: In München ist es gerade 6 Grad.' }),
    orbiCall('show', { card: places(), text: 'Ortskarte: Breuninger hat heute bis 20 Uhr offen.' }),
    orbiCall('show', { card: products(), text: 'Produktkarten: deine Barbour Ashby.' }),
    'echo END',
  ].join('\n'));
  expect(out.match(/HTTP=200/g)?.length).toBeGreaterThanOrEqual(3);
  await page.setViewportSize({ width: 900, height: 1100 });
  await openChat(page);
  await page.evaluate(() => localStorage.removeItem('orbit.weatherUnit'));
  await page.reload();
  await expect(page.locator('#connection')).toHaveText(/Live/);

  const wx = page.locator('.blk--weather').last();
  await expect(wx.locator('.blk-wx__big b')).toHaveText('6°');
  await expect(wx.locator('.blk-wx__days li')).toHaveCount(5);
  await expect(wx.locator('.blk-wx__foot')).toContainText('Apple Weather');

  const place = page.locator('.blk--places').last();
  await expect(place.locator('.blk-place__text .blk-sub')).toHaveText(['Shopping']);
  await expect(place.locator('.blk-source')).toHaveText('Google Maps');

  const prod = page.locator('.blk--products').last();
  await expect(prod.locator('.blk-prod')).toHaveCount(2);
  await expect(prod.locator('.blk-prod__note').first()).toHaveText('284,95 €');

  for (const theme of ['dark', 'light']) {
    await request.put('/api/settings', { data: { theme } });
    await page.reload();
    await expect(page.locator('#connection')).toHaveText(/Live/);
    await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
    await wx.scrollIntoViewIfNeeded();
    await snap(wx, shot(theme, 'wetter.png'));
    await snap(place, shot(theme, 'ort.png'));
    await snap(prod, shot(theme, 'produkte.png'));
  }

  // °F/°C: the switch changes the figures of this card and stays for the next load.
  await wx.locator('[data-unit="F"]').click();
  await expect(wx.locator('.blk-wx__big b')).toHaveText('43°');
  await expect(wx.locator('[data-unit="F"]')).toHaveAttribute('aria-pressed', 'true');
  await page.reload();
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(wx.locator('.blk-wx__big b')).toHaveText('43°');
  await wx.locator('[data-unit="C"]').click();
  await expect(wx.locator('.blk-wx__big b')).toHaveText('6°');

  // "Mehr anzeigen" shows the other days and folds them away again.
  await wx.locator('[data-wxmore]').click();
  await expect(wx.locator('.blk-wx__days li')).toHaveCount(7);
  await expect(wx.locator('[data-wxmore]')).toHaveText(/Weniger anzeigen/);
  await snap(wx, shot('light', 'wetter-mehr.png'));
  await wx.locator('[data-wxmore]').click();
  await expect(wx.locator('.blk-wx__days li')).toHaveCount(5);
  expect(violations).toEqual([]);
});

test('a row of products has the width of the other cards, shows that it goes on, and needs no title below the words of the Orbi', async ({ request, page }) => {
  const items = Array.from({ length: 6 }, (_, i) => ({ name: i === 2 ? 'Nothing CMF Headphone Pro' : `Kopfhörer ${i + 1}`, shop: 'Radhaus', price: `${59 + i},00 €`, rating: 4.4, features: ['Noise-Cancelling', '50 h Akku', 'faltbar'], image: `attachment:${image}` }));
  const out = await runAsOrbi(request, [orbiCall('show', { card: { type: 'products', title: 'Kabellose Kopfhörer', items }, text: 'Sechs Kopfhörer, mein Tipp ist der erste.' }), 'echo END'].join('\n'));
  expect(out).toContain('HTTP=200');
  await page.setViewportSize({ width: 1440, height: 1000 });
  await openChat(page);
  const prod = page.locator('.blk--products').last(), box = selector => prod.locator(selector).first().boundingBox();
  await expect(prod.locator('.blk-prod')).toHaveCount(6);
  const row = await box('.prod-strip');
  expect(row.width, 'as wide as the other cards').toBe(560);
  // Whole tiles, and how much of the next one shows: more than the 28 px fade, or the row would not read as going on.
  const strip = () => prod.locator('.prod-strip').evaluate(el => {
    const end = el.getBoundingClientRect().right, tiles = [...el.querySelectorAll('.blk-prod')].map(tile => tile.getBoundingClientRect());
    const next = tiles.find(tile => tile.right > end + .5);
    return { whole: tiles.filter(tile => tile.right <= end + .5).length, peek: next ? Math.round(end - next.left) : 0 };
  });
  const wide = await strip();
  expect(wide.whole).toBe(2);
  expect(wide.peek).toBeGreaterThan(40);
  await expect(prod.locator('.blk-head'), 'no heading over products').toHaveCount(0);
  await expect(prod.getByRole('list'), 'the title is only read out').toHaveAttribute('aria-label', /Kabellose Kopfhörer/);
  await expect(prod.locator('.prod-ph.is-dressed').first(), 'a product stands on white').toHaveCSS('background-color', /^(?:rgb\(255, 255, 255\)|lab\(100 0 0\))$/);
  // One long name does not push the price of its tile below the others.
  const tops = await prod.locator('.blk-prod__cost').evaluateAll(all => all.map(el => Math.round(el.getBoundingClientRect().top)));
  expect(new Set(tops).size).toBe(1);
  // A tap opens the page of the product in the place of the chat: the sidebar stays, and an arrow, Escape or the chat in the sidebar lead back.
  const sheet = page.locator('.pw'), side = await page.locator('#sidebar').boundingBox();
  await prod.locator('[data-open="0"]').click();
  await expect(sheet.locator('.pw-name')).toHaveText('Kopfhörer 1');
  const frame = await sheet.boundingBox();
  expect(frame.x).toBeGreaterThanOrEqual(side.x + side.width);
  expect([frame.x + frame.width, frame.height].map(Math.round)).toEqual([1440, 1000]);
  await expect(sheet.locator('.pw-acts .btn')).toHaveText(['In den Warenkorb', 'Jetzt kaufen']);
  await sheet.locator('[data-show="2"]').click();
  await expect(sheet.locator('.pw-name')).toHaveText('Nothing CMF Headphone Pro');
  await expect.poll(() => sheet.locator('.pw-body').evaluate(el => el.scrollTop)).toBe(0);
  await sheet.getByRole('button', { name: 'Zurück zum Chat' }).click();
  await expect(sheet).toHaveCount(0);
  await prod.locator('[data-open="0"]').click();
  await page.keyboard.press('Escape');
  await expect(sheet).toHaveCount(0);
  await prod.locator('[data-open="0"]').click();
  await page.locator('#sbPins button, #sbList button').first().click();
  await expect(sheet).toHaveCount(0);
  // On a phone the tiles stay large enough to read and the next one still shows.
  await page.setViewportSize({ width: 390, height: 800 });
  await expect.poll(async () => (await box('.blk-prod')).width).toBeGreaterThanOrEqual(140);
  await expect.poll(async () => (await strip()).peek).toBeGreaterThan(28);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
});
