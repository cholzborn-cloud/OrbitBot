import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { motionDone } from './helpers.js';

// The foot of the sidebar: the account button and the plugin button stand on the same columns as the chat rows above
// them and keep clear of the card's round corners. With SHOTS_DIR set the spec also saves screenshots.

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  for (const name of ['Orbi', 'Fina', 'Taro']) if (!bots.some(bot => bot.name === name)) await request.post('/api/bots', { data: { name } });
});
test.afterAll(async ({ request }) => { await request.put('/api/settings', { data: { theme: 'light', name: '', sidebar: { width: 335, collapsed: false } } }); });

async function start(page, { theme = 'light', width = 335, mini = false, mac = false, viewport = [1440, 560], userName = 'Constantin' } = {}) {
  await page.request.put('/api/settings', { data: { theme, name: userName, sidebar: { width, collapsed: mini } } });
  await page.emulateMedia({ colorScheme: theme });
  await page.setViewportSize({ width: viewport[0], height: viewport[1] });
  if (mac) await page.addInitScript(() => { document.documentElement.dataset.native = 'mac'; });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  if (viewport[0] <= 760) await page.locator('.window-bar #toggleSide').click();
  await expect(page.locator('#sbProfile')).toBeVisible();
  await expect(page.locator('.sb-row').first()).toBeVisible();
  await motionDone(page);
}

/** The free space around the foot's buttons inside the sidebar card, and where the rows above them start and end. */
const measure = page => page.evaluate(() => {
  const box = selector => document.querySelector(selector).getBoundingClientRect();
  const side = box('.side'), avatar = box('#sbProfileAvatar'), plugins = box('#sbPlugins'), row = document.querySelector('.sb-row');
  const figure = row.querySelector('.sb-fig').getBoundingClientRect(), words = row.querySelector('.sb-txt').getBoundingClientRect();
  const radius = parseFloat(getComputedStyle(document.querySelector('.side')).borderBottomLeftRadius);
  // The gap between a round button and the middle of the round corner.
  const corner = (circle, left) => {
    const inset = radius * (1 - Math.SQRT1_2);
    const x = left ? side.left + inset : side.right - inset, y = side.bottom - inset;
    return Math.hypot(circle.left + circle.width / 2 - x, circle.top + circle.height / 2 - y) - circle.width / 2;
  };
  return {
    side: side.width, radius,
    left: avatar.left - side.left, right: side.right - plugins.right,
    bottom: side.bottom - avatar.bottom, pluginsBottom: side.bottom - plugins.bottom,
    figureLeft: figure.left - side.left, wordsLeft: words.left - side.left, rowRight: side.right - row.getBoundingClientRect().right + parseFloat(getComputedStyle(row).paddingRight),
    nameLeft: box('#sbProfileName').left - side.left,
    centre: [avatar, plugins].map(item => item.left + item.width / 2 - side.left - side.width / 2),
    cornerLeft: corner(avatar, true), cornerRight: corner(plugins, false),
  };
});
const shot = async (page, name) => {
  if (!process.env.SHOTS_DIR) return;
  const side = await page.locator('.side').boundingBox();
  const height = Math.min(400, side.height);
  await page.screenshot({ path: join(process.env.SHOTS_DIR, `${name}.png`), clip: { x: 0, y: side.y + side.height - height, width: side.x + side.width + 40, height: height + (page.viewportSize().height - side.y - side.height) } });
};

for (const theme of ['light', 'dark']) for (const mac of [false, true]) for (const width of [280, 335, 440]) {
  test(`${theme}, ${mac ? 'Mac app' : 'web'}, sidebar ${width}: the foot stands on the columns of the rows, clear of the corners`, async ({ page }) => {
    await start(page, { theme, width, mac });
    const foot = await measure(page);
    expect(foot.side).toBeCloseTo(width - 16, 0); // the card, 8 px clear of the window and of the chat
    await shot(page, `${theme}-${mac ? 'mac' : 'web'}-${width}`);
    expect(foot.left).toBeCloseTo(foot.figureLeft, 0);
    expect(foot.nameLeft).toBeCloseTo(foot.wordsLeft, 0);
    expect(foot.right).toBeCloseTo(foot.rowRight, 0);
    expect(foot.right).toBeCloseTo(foot.left, 0);
    expect(foot.bottom).toBeGreaterThanOrEqual(foot.left);
    expect(foot.pluginsBottom).toBeCloseTo(foot.bottom, 0);
    expect(foot.cornerLeft).toBeGreaterThanOrEqual(12);
    expect(foot.cornerRight).toBeGreaterThanOrEqual(12);
  });
}

for (const theme of ['light', 'dark']) test(`${theme}, small rail: both buttons are centred and keep the same space below`, async ({ page }) => {
  await start(page, { theme, mini: true, mac: true });
  await expect(page.locator('body')).toHaveClass(/mini/);
  const foot = await measure(page);
  await shot(page, `${theme}-rail`);
  for (const centre of foot.centre) expect(Math.abs(centre)).toBeLessThanOrEqual(1);
  expect(foot.bottom).toBeGreaterThanOrEqual(12);
});

test('narrow window: the foot of the drawer keeps the same space', async ({ page }) => {
  await start(page, { viewport: [420, 780] });
  const foot = await measure(page);
  await shot(page, 'light-drawer');
  expect(foot.left).toBeCloseTo(foot.figureLeft, 0);
  expect(foot.bottom).toBeGreaterThanOrEqual(foot.left);
});

for (const theme of ['light', 'dark']) test(`${theme}: a long name stays short of the plugin button, and the open menu stands over the account button`, async ({ page }) => {
  await start(page, { theme, width: 280, mac: true, userName: 'Maximiliane Mustermann-Beispielhausen' });
  const name = await page.locator('#sbProfile').boundingBox(), plugins = await page.locator('#sbPlugins').boundingBox();
  expect(name.x + name.width).toBeLessThanOrEqual(plugins.x);
  await page.locator('#sbProfile').click();
  const menu = page.locator('.sb-me').first();
  await expect(menu).toBeVisible();
  await motionDone(page);
  await shot(page, `${theme}-menu`);
  const box = await menu.boundingBox();
  expect(box.y + box.height).toBeLessThanOrEqual(name.y);
  expect(box.x).toBeGreaterThanOrEqual((await page.locator('.side').boundingBox()).x);
});

test('standard width: a row stands 8 px inside the card, from x 16 to 319, the words start at 70, the foot ends at 311', async ({ page }) => {
  await start(page, { mac: true });
  const at = await page.evaluate(() => {
    const box = selector => document.querySelector(selector).getBoundingClientRect();
    const row = box('.sb-row'), words = box('.sb-row .sb-txt');
    return { left: row.left, right: row.right, figure: box('.sb-row .sb-fig').left, words: words.left, wordsEnd: row.right - parseFloat(getComputedStyle(document.querySelector('.sb-row')).paddingRight),
      preview: getComputedStyle(document.querySelector('.sb-row small')).lineHeight, avatar: box('#sbProfileAvatar').left, plugins: box('#sbPlugins').right };
  });
  expect(at).toEqual({ left: 16, right: 319, figure: 24, words: 70, wordsEnd: 311, preview: '20px', avatar: 24, plugins: 311 });
});

test('a saved width of 260, which the server still takes, is shown at 280', async ({ page }) => {
  await start(page, { width: 260 });
  expect((await page.locator('.side').boundingBox()).width).toBeCloseTo(280 - 16, 0);
});
