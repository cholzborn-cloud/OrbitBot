import { expect, test } from '@playwright/test';
import { motionDone } from './helpers.js';

// The person's own categories in the sidebar (setting orbiCategories), and right-click menus that close again.

let bots;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, orbiCategories: [], pins: [] } });
  for (const name of ['Orbi', 'Fina', 'Taro']) {
    const all = await (await request.get('/api/bots')).json();
    if (!all.some(bot => bot.name === name)) await request.post('/api/bots', { data: { name } });
  }
  bots = Object.fromEntries((await (await request.get('/api/bots')).json()).map(bot => [bot.name, bot.id]));
});
test.afterAll(async ({ request }) => { await request.put('/api/settings', { data: { orbiCategories: [], pins: [], sidebar: { width: 335, collapsed: false } } }); });

async function start(page, categories, { mini = false } = {}) {
  await page.request.put('/api/settings', { data: { orbiCategories: categories, sidebar: { width: 335, collapsed: mini } } });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(page.locator('.sb-row').first()).toBeVisible();
  await motionDone(page);
}
const stored = async page => (await (await page.request.get('/api/settings')).json()).orbiCategories;
const names = async page => (await stored(page)).map(category => category.name);
const row = (page, name) => page.locator(`#sbList .sb-row[aria-label^="${name}"]`);
const header = (page, name) => page.locator('#sbList button.sb-cat', { hasText: name });
const two = () => [{ id: 'work', name: 'Arbeit', botIds: [bots.Fina] }, { id: 'school', name: 'Schule', botIds: [] }];
const inCategory = async (page, id) => (await stored(page)).find(category => category.id === id).botIds;
async function rowMenu(page, name) {
  await row(page, name).click({ button: 'right' });
  await page.locator('.popover [data-key="category"]').hover();
}
const item = (page, label) => page.locator('.popover').getByRole('menuitem', { name: label, exact: true }); // „Arbeit“ is also part of „Bearbeiten“

test('a category is made from an Orbi’s menu, holds it, is renamed and deleted; the Orbi stays', async ({ page }) => {
  await start(page, []);
  await rowMenu(page, 'Taro');
  await item(page, 'Neue Kategorie …').click();
  await page.getByRole('dialog', { name: 'Neue Kategorie' }).getByRole('textbox').fill('Privat');
  await page.getByRole('button', { name: 'Anlegen' }).click();
  await expect(header(page, 'Privat')).toBeVisible();
  await expect.poll(async () => (await stored(page))[0]?.botIds).toEqual([bots.Taro]);

  await header(page, 'Privat').click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Umbenennen' }).click();
  await page.getByRole('dialog', { name: 'Kategorie umbenennen' }).getByRole('textbox').fill('Zuhause');
  await page.getByRole('button', { name: 'Speichern' }).click();
  await expect.poll(() => names(page)).toEqual(['Zuhause']);

  await header(page, 'Zuhause').click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Kategorie löschen' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: /Löschen/ }).click();
  await expect.poll(() => stored(page)).toEqual([]);
  await expect(row(page, 'Taro')).toBeVisible();
});

test('an Orbi moves between categories by menu and by dragging onto a heading', async ({ page }) => {
  await start(page, two());
  await rowMenu(page, 'Taro');
  await item(page, 'Arbeit').click();
  await expect.poll(() => inCategory(page, 'work')).toEqual([bots.Fina, bots.Taro]);

  await motionDone(page);
  const from = await row(page, 'Taro').boundingBox(), to = await header(page, 'Schule').boundingBox();
  await page.mouse.move(from.x + 60, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(to.x + 60, to.y + to.height / 2, { steps: 8 });
  await page.mouse.up();
  await expect.poll(() => inCategory(page, 'school')).toEqual([bots.Taro]);
  expect(await inCategory(page, 'work')).toEqual([bots.Fina]);

  await motionDone(page);
  await rowMenu(page, 'Taro');
  await item(page, 'Aus der Kategorie nehmen').click();
  await expect.poll(() => inCategory(page, 'school')).toEqual([]);
});

test('keyboard moves and collapses categories, and a reload keeps both', async ({ page }) => {
  await start(page, two());
  await header(page, 'Arbeit').focus();
  await page.keyboard.press('Alt+ArrowDown');
  await expect.poll(() => names(page)).toEqual(['Schule', 'Arbeit']);
  await header(page, 'Arbeit').focus();
  await page.keyboard.press('Enter');
  await expect(header(page, 'Arbeit')).toHaveAttribute('aria-expanded', 'false');
  await expect(row(page, 'Fina')).toHaveCount(0);
  await expect.poll(async () => (await stored(page))[1].collapsed).toBe(true);
  await page.reload();
  await expect(header(page, 'Arbeit')).toHaveAttribute('aria-expanded', 'false');
  await expect(page.locator('#sbList button.sb-cat .sb-cat-name')).toHaveText(['Schule', 'Arbeit']);
});

test('the narrow sidebar shows the headings short and inside its edges', async ({ page }) => {
  await start(page, two(), { mini: true });
  await expect(header(page, 'Arbeit').locator('.sb-cat-short')).toHaveText('Ar');
  const fits = await page.evaluate(() => {
    const side = document.querySelector('.side').getBoundingClientRect();
    return [...document.querySelectorAll('#sbList button.sb-cat, #sbList .sb-row')].every(el => { const box = el.getBoundingClientRect(); return box.left >= side.left && box.right <= side.right; });
  });
  expect(fits).toBe(true);
});

test('a second right click closes a context menu, wherever it lands, and free header room opens none', async ({ page }) => {
  await start(page, []);
  const menu = page.locator('.popover');
  const box = await row(page, 'Fina').boundingBox();
  const point = [box.x + 80, box.y + box.height / 2];
  await page.mouse.click(...point, { button: 'right' });
  await expect(menu).toBeVisible();
  await page.mouse.click(...point, { button: 'right' });
  await expect(menu).toHaveCount(0);
  await page.mouse.click(...point, { button: 'right' });
  await expect(menu).toBeVisible();
  await page.mouse.click(900, 450, { button: 'right' });
  await expect(menu).toHaveCount(0);

  const pill = await page.locator('#pill').boundingBox();
  await page.mouse.click(pill.x + pill.width + 80, pill.y + pill.height / 2, { button: 'right' });
  await expect(menu).toHaveCount(0);
  await page.locator('#pill').click({ button: 'right' });
  await expect(menu).toBeVisible();
});
