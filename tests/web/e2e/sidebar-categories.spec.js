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

/** Every save from the page goes through `gate` first. */
const onSave = (page, gate) => page.route('**/api/settings', async route => {
  if (route.request().method() === 'PUT') await gate(route); else await route.fallback();
});

test('a change from another device in between is kept: the save is made again on the new list', async ({ page }) => {
  await start(page, two());
  let once = true;
  await onSave(page, async route => {
    if (once) {
      once = false;
      await page.request.put('/api/settings', { data: { orbiCategories: [two()[0], { ...two()[1], name: 'Uni' }] } });
    }
    await route.fallback();
  });
  await header(page, 'Arbeit').click();
  await expect.poll(async () => (await stored(page)).map(category => [category.name, category.collapsed])).toEqual([['Arbeit', true], ['Uni', false]]);
  await expect(page.locator('#sbList button.sb-cat .sb-cat-name')).toHaveText(['Arbeit', 'Uni']);
});

test('quick clicks are saved one after another, and another settings change does not undo them', async ({ page }) => {
  await start(page, two());
  let release, sent = 0;
  const held = new Promise(resolve => { release = resolve; });
  await onSave(page, async route => { sent += 1; await held; await route.fallback(); });
  await header(page, 'Arbeit').click();
  await header(page, 'Schule').click();
  await header(page, 'Arbeit').click();
  await header(page, 'Arbeit').click();
  await page.request.put('/api/settings', { data: { theme: 'dark' } }); // its event carries the old list
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  await expect(header(page, 'Arbeit')).toHaveAttribute('aria-expanded', 'false');
  await expect(header(page, 'Schule')).toHaveAttribute('aria-expanded', 'false');
  expect(sent).toBe(1);
  release();
  await expect.poll(async () => (await stored(page)).map(category => category.collapsed)).toEqual([true, true]);
  await page.request.put('/api/settings', { data: { theme: 'light' } });
});

test('a refused new category leaves nothing behind, and its Orbi stays where it was', async ({ page }) => {
  await start(page, []);
  await onSave(page, route => route.fulfill({ status: 400, json: { error: 'orbiCategories must be a list', code: 'bad_request' } }));
  await rowMenu(page, 'Taro');
  await item(page, 'Neue Kategorie …').click();
  await page.getByRole('dialog', { name: 'Neue Kategorie' }).getByRole('textbox').fill('Privat');
  await page.getByRole('button', { name: 'Anlegen' }).click();
  await expect(page.getByRole('dialog', { name: 'Neue Kategorie' }).getByRole('alert')).not.toBeEmpty();
  await expect(page.locator('#sbList button.sb-cat')).toHaveCount(0);
  await expect(row(page, 'Taro')).toBeVisible();
  expect(await stored(page)).toEqual([]);
});

test('without a connection the typed name of a category stays, and the next try saves it once', async ({ page }) => {
  await start(page, two());
  let tries = 0;
  await onSave(page, route => tries++ ? route.continue() : route.abort());
  await rowMenu(page, 'Taro');
  await item(page, 'Neue Kategorie …').click();
  const dialog = page.getByRole('dialog', { name: 'Neue Kategorie' });
  await dialog.getByRole('textbox').fill('Privat');
  await dialog.getByRole('button', { name: 'Anlegen' }).click();
  await expect(dialog.getByRole('alert')).toContainText('Verbindung');
  await expect(dialog.getByRole('textbox')).toHaveValue('Privat');
  await dialog.getByRole('button', { name: 'Anlegen' }).click();
  await expect(dialog).toHaveCount(0);
  expect(await names(page)).toEqual(['Arbeit', 'Schule', 'Privat']);
});

test('renaming a category that another window deleted says so', async ({ page }) => {
  await start(page, two());
  await header(page, 'Schule').click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Umbenennen' }).click();
  const dialog = page.getByRole('dialog', { name: 'Kategorie umbenennen' });
  await dialog.getByRole('textbox').fill('Uni');
  await page.request.put('/api/settings', { data: { orbiCategories: two().slice(0, 1) } });
  await expect(header(page, 'Schule')).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Speichern' }).click();
  await expect(dialog.getByRole('alert')).toContainText('gibt es nicht mehr');
  expect(await names(page)).toEqual(['Arbeit']);
});

test('a category deleted while its new name is on the way says so too', async ({ page }) => {
  await start(page, two());
  await onSave(page, async route => {
    await page.request.put('/api/settings', { data: { orbiCategories: two().slice(0, 1) } });
    await route.fallback();
  });
  await header(page, 'Schule').click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Umbenennen' }).click();
  const dialog = page.getByRole('dialog', { name: 'Kategorie umbenennen' });
  await dialog.getByRole('textbox').fill('Uni');
  await dialog.getByRole('button', { name: 'Speichern' }).click();
  await expect(dialog.getByRole('alert')).toContainText('gibt es nicht mehr');
  await expect(dialog.getByRole('textbox')).toHaveValue('Uni');
  expect(await names(page)).toEqual(['Arbeit']);
});

test('a heading keeps the keyboard focus while it moves up and down', async ({ page }) => {
  await start(page, two());
  await header(page, 'Schule').focus();
  await page.keyboard.press('Alt+ArrowUp');
  await expect.poll(() => names(page)).toEqual(['Schule', 'Arbeit']);
  await expect(header(page, 'Schule')).toBeFocused();
  await page.keyboard.press('Alt+ArrowDown');
  await expect.poll(() => names(page)).toEqual(['Arbeit', 'Schule']);
  await expect(header(page, 'Schule')).toBeFocused();
});

test('Escape ends a drag, and letting go afterwards opens nothing', async ({ page }) => {
  await start(page, two());
  const current = () => page.locator('#sbList .sb-row[aria-current]').getAttribute('aria-label');
  await row(page, 'Orbi').click();
  const before = await current();
  const box = await row(page, 'Taro').boundingBox();
  await page.mouse.move(box.x + 60, box.y + 10);
  await page.mouse.down();
  await page.mouse.move(box.x + 60, box.y + 30, { steps: 4 });
  await expect(page.locator('.sb-ghost')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('.sb-ghost')).toHaveCount(0);
  await page.waitForTimeout(150);
  await page.mouse.move(box.x + 60, box.y + 12);
  await page.mouse.up();
  await page.waitForTimeout(150);
  expect(await current()).toBe(before);
  await row(page, 'Taro').click(); // the next real click counts
  await expect(row(page, 'Taro')).toHaveAttribute('aria-current', 'true');
});

test('the short heading keeps an emoji and a flag whole', async ({ page }) => {
  await start(page, [{ id: 'a', name: '👨‍👩‍👧 Familie', botIds: [] }, { id: 'b', name: '🇩🇪 Deutsch', botIds: [] }], { mini: true });
  await expect(page.locator('#sbList button.sb-cat .sb-cat-short')).toHaveText(['👨‍👩‍👧', '🇩🇪']);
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

test('a category folds with copies that leave nothing behind, however fast it is clicked', async ({ page }) => {
  await start(page, two());
  await header(page, 'Arbeit').click();
  await expect(page.locator('#sbList [data-fold="work"]')).toHaveCount(1); // the row slips away under its heading
  await expect(row(page, 'Fina')).toHaveCount(0);
  for (let i = 0; i < 9; i += 1) await header(page, 'Arbeit').click();
  await motionDone(page);
  await expect(page.locator('#sbList [aria-hidden="true"][inert]')).toHaveCount(0);
  await expect(row(page, 'Fina')).toHaveCount(1); // ten clicks: open again
  await header(page, 'Arbeit').press('Enter'); // the keyboard folds at once
  await expect(row(page, 'Fina')).toHaveCount(0);
  await expect(page.locator('#sbList [data-fold]')).toHaveCount(0);
});

test('a dragged Orbi hangs at the pointer as its own row and flies home when it is not dropped', async ({ page }) => {
  await start(page, two());
  const box = await row(page, 'Taro').boundingBox();
  await page.mouse.move(box.x + 60, box.y + 10);
  await page.mouse.down();
  await page.mouse.move(box.x + 90, box.y + 40, { steps: 4 });
  const copy = page.locator('#sidebar > .sb-ghost');
  await expect(copy).toHaveClass(/sb-row.*lifted/);
  await expect(copy.locator('.sb-txt b')).toHaveText('Taro');
  await expect.poll(async () => Math.round((await copy.boundingBox()).x - box.x)).toBeGreaterThanOrEqual(25); // it follows the pointer 1:1; lifted to 1.02 its edge stands a little further out
  await page.mouse.move(box.x + 500, box.y + 40, { steps: 4 }); // beside the sidebar: no target
  await page.mouse.up();
  await expect(copy).toHaveCount(0);
  await expect(page.locator('#sbList .dragging')).toHaveCount(0);
});

test('an Orbi is glad after an answer, not after an error or a stop', async ({ page }) => {
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
  await page.request.put('/api/settings', { data: { orbiCategories: [], sidebar: { width: 335, collapsed: false } } });
  await page.goto('/');
  await expect(page.locator('.sb-row').first()).toBeVisible();
  const figure = row(page, 'Taro').locator('.orbi');
  const send = events => page.evaluate(events => { for (const event of events) window.__stream.onmessage({ data: JSON.stringify(event) }); }, events);
  const working = on => ({ type: 'status', botId: bots.Taro, working: on });
  const answer = (id, extra) => ({ type: 'message', message: { id, botId: bots.Taro, role: 'bot', text: 'Fertig.', at: Date.now(), msgKind: 'final', ...extra } });
  const joys = () => page.evaluate(() => window.__joys);
  await page.evaluate(() => { window.__joys = []; window.addEventListener('orbit:orbi-joy', event => window.__joys.push(event.detail.botId)); });

  await send([working(true), answer(901, { error: true }), working(false)]);
  await send([working(true), working(false)]); // no answer at all
  await page.evaluate(botId => window.dispatchEvent(new CustomEvent('orbit:run-stopped', { detail: { botId } })), bots.Taro);
  await send([working(true)]);
  await page.evaluate(botId => window.dispatchEvent(new CustomEvent('orbit:run-stopped', { detail: { botId } })), bots.Taro);
  await send([answer(902), working(false)]);
  expect(await joys()).toEqual([]);
  await expect(figure).not.toHaveAttribute('data-state', 'done');

  await send([working(true), answer(903), working(true), working(false)]);
  await expect(figure).toHaveAttribute('data-state', 'done');
  expect(await joys()).toEqual([bots.Taro]);
  await expect(figure).toHaveAttribute('data-state', 'normal', { timeout: 4000 });
});

test('the saved answer of the server cuts off no heading that opens or closes', async ({ page }) => {
  await start(page, [{ id: 'work', name: 'Arbeit', collapsed: true, botIds: [bots.Fina, bots.Taro] }, { id: 'school', name: 'Schule', botIds: [] }]);
  // The real save, only late enough to come back in the middle of the movement.
  await page.route('**/api/settings', async route => { if (route.request().method() !== 'GET') await new Promise(done => setTimeout(done, 100)); await route.continue(); });
  await page.evaluate(() => {
    window.__cut = [];
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (...args) { const animation = animate.apply(this, args); animation.oncancel = () => window.__cut.push(this.dataset.flip || this.className); return animation; };
  });
  for (let i = 0; i < 2; i += 1) {
    const saved = page.waitForResponse(response => response.url().endsWith('/api/settings') && response.request().method() !== 'GET');
    await header(page, 'Arbeit').click();
    await saved;
    await page.waitForTimeout(500);
  }
  expect(await page.evaluate(() => window.__cut)).toEqual([]);
});
