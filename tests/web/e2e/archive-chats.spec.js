import { expect, test } from '@playwright/test';
import { motionDone } from './helpers.js';

// Archived chats (settings `archived`): out of the sidebar, still in the search, back by the list or a new message.
test.describe.configure({ mode: 'serial' });

const SHOTS = 'test-results/screens'; // not in Git
let bot, helper, group;

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, theme: 'dark', language: 'de', archived: {} } });
  bot = await (await request.post('/api/bots', { data: { name: 'Ablage' } })).json();
  helper = await (await request.post('/api/bots', { data: { name: 'Helfa' } })).json();
  group = await (await request.post('/api/groups', { data: { name: 'Archivgruppe', members: [bot.id, helper.id] } })).json();
  // A new Orbi's first turn writes a message in the background; one that came after "Archivieren" would rightly bring the chat back.
  await expect.poll(async () => {
    const all = await (await request.get('/api/bots')).json();
    return [bot, helper].every(item => { const now = all.find(entry => entry.id === item.id); return now?.lastMessageAt != null && !now.working; });
  }, { timeout: 20000 }).toBe(true);
});

test.afterAll(async ({ request }) => {
  await request.delete(`/api/groups/${group.id}`);
  for (const item of [bot, helper]) await request.delete(`/api/bots/${item.id}`);
  await request.put('/api/settings', { data: { archived: {}, pins: null, theme: 'dark' } });
});

const row = (page, name) => page.locator(`#sbList .sb-row[aria-label^="${name}"]`);
async function menuOf(page, name) {
  const menu = page.locator('#orbisMenu');
  await expect(async () => {
    await page.locator(`#sidebar [aria-label^="${name}"]`).first().click({ button: 'right', timeout: 3000 });
    await expect(menu).toBeVisible({ timeout: 3000 });
  }).toPass({ timeout: 15000 });
  await motionDone(page);
  return menu;
}

test('archive from the menu, find it in the search, restore it from the list, and a new message brings it back', async ({ page, request }) => {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(page.locator('#sbArchive')).toBeHidden();

  // The Orbi menu: "Archivieren" right after "Anheften".
  let menu = await menuOf(page, 'Ablage');
  const actions = await menu.locator('.menu-item[data-key]').evaluateAll(list => list.map(item => item.dataset.key));
  expect(actions.slice(0, 2)).toEqual(['pin', 'archive']);
  await menu.locator('[data-key="archive"]').click();
  await expect(row(page, 'Ablage')).toHaveCount(0);
  await expect(page.locator('#sbArchive')).toBeVisible();
  await expect(page.locator('#sbArchive small')).toHaveText('1 Chat');

  // The group menu has it too.
  menu = await menuOf(page, 'Archivgruppe');
  await menu.locator('[data-key="archive"]').click();
  await expect(row(page, 'Archivgruppe')).toHaveCount(0);
  await expect(page.locator('#sbArchive small')).toHaveText('2 Chats');

  // Stored on the server: a reload keeps both archived.
  const stored = (await (await request.get('/api/settings')).json()).archived;
  expect(Object.keys(stored).sort()).toEqual([`bot:${bot.id}`, `group:${group.id}`].sort());
  await page.reload();
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(page.locator('#sbArchive small')).toHaveText('2 Chats');
  await expect(row(page, 'Ablage')).toHaveCount(0);

  // The search still finds an archived chat, and its menu offers "Wiederherstellen" instead of pinning.
  await page.locator('#openSearch').click();
  await page.locator('#globalSearchInput').fill('Ablage');
  const hit = page.locator('.search-hit', { hasText: 'Ablage' }).first();
  await expect(hit).toBeVisible();
  await hit.click();
  await expect(page.locator('#globalSearchInput')).toBeHidden();
  await expect(row(page, 'Ablage')).toHaveCount(0); // open, but still archived
  await page.locator('#chatMore').click();
  menu = page.locator('#orbisMenu');
  await expect(menu).toBeVisible();
  await motionDone(page);
  expect(await menu.locator('.menu-item[data-key]').evaluateAll(list => list.map(item => item.dataset.key)).then(keys => keys.slice(0, 2))).toEqual(['archive', 'edit']);
  await expect(menu.locator('[data-key="archive"]')).toHaveText('Wiederherstellen');
  await page.keyboard.press('Escape');
  await expect(menu).toBeHidden();

  for (const theme of ['dark', 'light']) {
    await request.put('/api/settings', { data: { theme } });
    await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
    await page.locator('#sbArchive').click();
    const list = page.locator('#sbArchiveMenu');
    await expect(list).toBeVisible();
    await motionDone(page);
    await page.screenshot({ path: `${SHOTS}/archive-list-${theme}.png` });
    await page.keyboard.press('Escape');
    await expect(list).toBeHidden();
  }

  // Picking one in the list restores and opens it.
  await page.locator('#sbArchive').click();
  const list = page.locator('#sbArchiveMenu');
  await expect(list.locator('.menu-item')).toHaveCount(2);
  await expect(list).toContainText('Archivgruppe');
  await expect(list).toContainText('Ablage');
  await list.locator(`[data-key="group:${group.id}"]`).click();
  await expect(row(page, 'Archivgruppe')).toHaveCount(1);
  await expect(page.locator('#sbArchive small')).toHaveText('1 Chat');
  await expect.poll(async () => Object.keys((await (await request.get('/api/settings')).json()).archived)).toEqual([`bot:${bot.id}`]);

  // A new message in the archived chat brings it back by itself.
  await request.post(`/api/bots/${bot.id}/messages`, { data: { text: 'Bist du noch da?' } });
  await expect(row(page, 'Ablage')).toHaveCount(1);
  await expect(page.locator('#sbArchive')).toBeHidden();
  expect(errors).toEqual([]);
});

const idle = (request, id) => expect.poll(async () => (await (await request.get('/api/bots')).json()).find(item => item.id === id).working, { timeout: 30000 }).toBeFalsy();
const settings = async request => (await request.get('/api/settings')).json();

test('archiving the main Orbi takes it out of the pins and the ⌘ order; a refused save puts a chat back', async ({ page, request }) => {
  const main = (await (await request.get('/api/bots')).json()).find(item => item.primary);
  await request.put('/api/settings', { data: { archived: {}, pins: null } }); // null: the default pin, the main Orbi
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const tile = page.locator(`#sbPins [aria-label^="${main.name}"]`);
  await expect(tile).toHaveCount(1);

  const menu = await menuOf(page, main.name);
  await menu.locator('[data-key="archive"]').click();
  await expect(tile).toHaveCount(0);
  await expect.poll(async () => { const now = await settings(request); return [now.pins, Object.keys(now.archived)]; }).toEqual([[], [`bot:${main.id}`]]);
  // ⌘1 … ⌘9 follow the sidebar: an archived chat has no number.
  const order = await page.evaluate(async () => (await import('/assets/sidebar.js')).chatOrder());
  expect(order.some(item => item.id === main.id)).toBe(false);
  expect(order.some(item => item.id === helper.id)).toBe(true);
  await request.put('/api/settings', { data: { archived: {}, pins: null } });
  await expect(tile).toHaveCount(1);

  // The server refuses the save (here: the limit of 200): the error shows and the chat stays in the sidebar.
  await page.route('**/api/settings', route => route.request().method() === 'PUT'
    ? route.fulfill({ status: 400, json: { error: 'archived may contain at most 200 chats' } }) : route.continue());
  const helpMenu = await menuOf(page, 'Helfa');
  await helpMenu.locator('[data-key="archive"]').click();
  await expect(page.locator('#toast')).toBeVisible();
  await expect(row(page, 'Helfa')).toHaveCount(1);
  await expect(page.locator('#sbArchive')).toBeHidden();
  expect(await page.evaluate(async () => Object.keys((await import('/assets/core/app.js')).store.get().archived))).toEqual([]);
  await page.unroute('**/api/settings');
  expect((await settings(request)).archived).toEqual({});
});

test('a pinned chat: a refused save gives the pin back; a mark the server drops keeps the chat and its pin', async ({ page, request }) => {
  const key = `bot:${helper.id}`;
  await request.put('/api/settings', { data: { archived: {}, pins: [key] } });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const tile = page.locator(`#sbPins [aria-label^="Helfa"]`);
  await expect(tile).toHaveCount(1);
  const shown = () => page.evaluate(async () => { const { store } = await import('/assets/core/app.js'); const now = store.get(); return { pins: now.pins, archived: Object.keys(now.archived) }; });

  // The server refuses the save: the chat and its pin come back.
  await page.route('**/api/settings', route => route.request().method() === 'PUT'
    ? route.fulfill({ status: 400, json: { error: 'archived may contain at most 200 chats' } }) : route.continue());
  await (await menuOf(page, 'Helfa')).locator('[data-key="archive"]').click();
  await expect(page.locator('#toast')).toBeVisible();
  await expect(tile).toHaveCount(1);
  expect(await shown()).toEqual({ pins: [key], archived: [] });
  await page.unroute('**/api/settings');

  // A message newer than the mark came while the save was on its way (here: the mark is sent as 0, older than every
  // message): the server drops the mark, so the new message keeps the chat in the sidebar, and its pin with it.
  await page.route('**/api/settings', async route => {
    const body = route.request().postDataJSON();
    if (route.request().method() !== 'PUT' || !body?.archived?.[key]) return route.continue();
    return route.continue({ postData: JSON.stringify({ ...body, archived: { ...body.archived, [key]: 0 } }) });
  });
  await (await menuOf(page, 'Helfa')).locator('[data-key="archive"]').click();
  await expect.poll(async () => { const now = await settings(request); return [now.pins, now.archived]; }).toEqual([[key], {}]);
  await expect(tile).toHaveCount(1);
  await expect(page.locator('#sbArchive')).toBeHidden();
  expect(await shown()).toEqual({ pins: [key], archived: [] });
  await page.unroute('**/api/settings');
  await request.put('/api/settings', { data: { archived: {}, pins: null } });
});

test('a chat that a new message brought back stays in the sidebar after its messages are cleared', async ({ page, request }) => {
  await idle(request, bot.id);
  const at = new Date((await (await request.get('/api/bots')).json()).find(item => item.id === bot.id).lastMessageAt).getTime();
  await request.put('/api/settings', { data: { archived: { [`bot:${bot.id}`]: at } } });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(row(page, 'Ablage')).toHaveCount(0);
  // A new message brings it back, then "Chat leeren": the old mark must not archive the empty chat again.
  await request.post(`/api/bots/${bot.id}/messages`, { data: { text: 'Noch eine Frage' } });
  await expect(row(page, 'Ablage')).toHaveCount(1);
  await idle(request, bot.id);
  await expect.poll(async () => (await request.delete(`/api/bots/${bot.id}/messages`)).status(), { timeout: 30000 }).toBe(200);
  await expect.poll(async () => (await settings(request)).archived).toEqual({});
  await page.reload();
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(row(page, 'Ablage')).toHaveCount(1);
  await expect(page.locator('#sbArchive')).toBeHidden();
});
