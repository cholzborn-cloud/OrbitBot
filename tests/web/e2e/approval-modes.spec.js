import { expect, test } from '@playwright/test';

// The three approval modes (ADR 33) in the message bar and in the settings: menu, submenu, badge, saving, failure,
// group chat, keyboard, narrow window. The mode itself is mocked, so the spec holds with and without the server's half.

test.describe.configure({ mode: 'serial' });

const json = (body, status = 200) => ({ status, contentType: 'application/json', body: JSON.stringify(body) });
let bot, group;
const made = []; // what this spec created: other specs share the server and count Orbis and groups

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, name: 'Test' } });
  let bots = await (await request.get('/api/bots')).json();
  if (bots.length < 2) {
    made.push(`bots/${(await (await request.post('/api/bots', { data: { name: 'Kilian' } })).json()).id}`);
    bots = await (await request.get('/api/bots')).json();
  }
  bot = bots[0];
  group = (await (await request.get('/api/groups')).json())[0];
  if (!group) {
    group = await (await request.post('/api/groups', { data: { name: 'Freigaben-Gruppe', members: bots.slice(0, 2).map(item => item.id) } })).json();
    made.unshift(`groups/${group.id}`);
  }
});
test.afterAll(async ({ request }) => {
  for (const path of made) expect((await request.delete(`/api/${path}`)).ok(), path).toBe(true);
});

/** The app with the given mode of the Orbi and default of the settings; `sent` collects what is saved, `fail` refuses it. */
async function start(page, { mode, standard = 'auto', fail = false, hash = `#bot=${bot.id}`, wait = 0 } = {}) {
  const state = { sent: [], settings: [], fail, errors: [], mode, standard };
  page.on('pageerror', error => state.errors.push(error.message));
  const withMode = item => (item.id === bot.id ? { ...item, approvalMode: state.mode } : item);
  await page.route(url => ['/api/bots', '/api/state'].includes(url.pathname), async route => {
    if (route.request().method() !== 'GET') return route.continue();
    const response = await route.fetch(), body = await response.json();
    return route.fulfill({ response, json: Array.isArray(body) ? body.map(withMode) : { ...body, ...(body.bots ? { bots: body.bots.map(withMode) } : {}) } });
  });
  await page.route(url => url.pathname === `/api/bots/${bot.id}`, async route => {
    const body = route.request().method() === 'PATCH' ? route.request().postDataJSON() : {};
    if (!body.approvalMode) return route.continue();
    state.sent.push(body);
    if (wait) await new Promise(resolve => setTimeout(resolve, wait));
    if (state.fail) return route.fulfill(json({ error: 'boom' }, 500));
    state.mode = body.approvalMode;
    return route.fulfill(json({ ...bot, approvalMode: state.mode }));
  });
  await page.route(url => url.pathname === '/api/settings', async route => {
    if (route.request().method() === 'PUT' && route.request().postDataJSON().approvalMode) {
      state.settings.push(route.request().postDataJSON());
      if (state.fail) return route.fulfill(json({ error: 'boom' }, 500));
      state.standard = route.request().postDataJSON().approvalMode;
      const saved = await (await route.fetch({ method: 'GET', postData: undefined })).json();
      return route.fulfill(json({ ...saved, approvalMode: state.standard }));
    }
    const response = await route.fetch();
    return route.fulfill({ response, json: { ...await response.json(), approvalMode: state.standard } });
  });
  await page.goto(`/${hash}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(page.locator('#chatInput')).toBeEnabled();
  return state;
}
const root = page => page.locator('.context-menu__popover:not(.context-menu__popover--sub):not([data-exiting])');
const sub = page => page.locator('.context-menu__popover--sub:not([data-exiting])');
const row = (page, mode) => sub(page).locator(`[data-key="mode:${mode}"]`);
const settings = page => page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'security' }, cancelable: true })));

test('plus menu: files, folder and the approvals with the current mode; hovering opens the three modes beside it', async ({ page }) => {
  const state = await start(page); // no mode in the answer: the Orbi is on Auto
  await page.locator('#chatAttach').click();
  await expect(root(page).locator('.menu-item [data-slot="label"]')).toHaveText(['Dateien', 'Ordner', 'Freigaben']);
  await expect(root(page).locator('[data-key="approvals"] [data-slot="value"]')).toHaveText('Auto');
  await root(page).locator('[data-key="approvals"]').hover();
  await expect(sub(page)).toBeVisible();
  await expect(sub(page).locator('[role="menuitemradio"] [data-slot="label"]')).toHaveText(['Nachfragen', 'Auto', 'Alles erlauben']);
  await expect(sub(page).locator('[data-slot="description"]')).toHaveText(['Fragt vor jedem riskanten Schritt', 'Prüft selbst, fragt selten', 'Fragt nur bei Geld, nicht bei Logins']);
  await expect(sub(page).locator('[aria-checked="true"]')).toHaveAttribute('data-key', 'mode:auto');
  await expect(sub(page).locator('[data-slot="badge"]')).toHaveText(['Standard']);
  await expect(row(page, 'auto').locator('[data-slot="badge"]')).toBeVisible();
  const [menu, beside] = [await root(page).boundingBox(), await sub(page).boundingBox()];
  expect(Math.round(beside.x - menu.x - menu.width)).toBe(8);
  expect(Math.abs(beside.y + beside.height - menu.y - menu.height)).toBeLessThan(2); // grows upwards, like its menu
  expect(await sub(page).locator('[data-slot="description"]').evaluateAll(lines => lines.map(line => line.scrollWidth <= line.clientWidth && line.clientHeight < 20))).toEqual([true, true, true]);
  expect(state.errors).toEqual([]);
});

test('the badge follows the default of the settings, the check the Orbi', async ({ page }) => {
  await start(page, { mode: 'ask', standard: 'all' });
  await page.locator('#chatAttach').click();
  await root(page).locator('[data-key="approvals"]').hover();
  await expect(row(page, 'all').locator('[data-slot="badge"]')).toHaveText('Standard');
  await expect(sub(page).locator('[data-slot="badge"]')).toHaveCount(1);
  await expect(row(page, 'ask')).toHaveAttribute('aria-checked', 'true');
});

test('choosing saves at once: the sign beside the plus shows before the server answered', async ({ page }) => {
  const state = await start(page, { mode: 'auto', wait: 800 });
  await expect(page.locator('#chatMode')).toBeHidden();
  await page.locator('#chatAttach').click();
  await root(page).locator('[data-key="approvals"]').click();
  await row(page, 'all').click();
  await expect(page.locator('#chatMode')).toBeVisible({ timeout: 500 });
  await expect(page.locator('#chatMode')).toHaveAccessibleName(/Alles erlauben, fragt nur bei Geld/);
  await expect(root(page)).toHaveCount(0);
  await expect(page.locator('#chatAnnounce')).toHaveText('Freigaben: Alles erlauben');
  expect(state.sent).toEqual([{ approvalMode: 'all' }]);
  // The sign opens the three modes directly.
  await page.locator('#chatMode').click();
  await expect(root(page).locator('[role="menuitemradio"]')).toHaveCount(3);
  await root(page).locator('[data-key="mode:ask"]').click();
  await expect(page.locator('#chatMode')).toBeHidden();
  await expect.poll(() => state.sent.length).toBe(2);
  expect(state.errors).toEqual([]);
});

test('a failed save puts the old mode back and says so', async ({ page }) => {
  const state = await start(page, { mode: 'auto', fail: true });
  await page.locator('#chatAttach').click();
  await root(page).locator('[data-key="approvals"]').click();
  await row(page, 'all').click();
  await expect(page.locator('#toast')).toContainText('Freigaben nicht geändert');
  await expect(page.locator('#chatMode')).toBeHidden();
  await page.locator('#chatAttach').click();
  await expect(root(page).locator('[data-slot="value"]')).toHaveText('Auto');
  expect(state.errors).toEqual([]);
});

test('a group chat has no approvals row and no sign', async ({ page }) => {
  await start(page, { mode: 'all', hash: `#group=${group.id}` });
  await page.locator('#chatAttach').click();
  await expect(root(page).locator('.menu-item')).toHaveCount(2);
  await expect(page.locator('#chatMode')).toBeHidden();
});

test('the diagonal way to the submenu crosses the rows between without closing it', async ({ page }) => {
  await page.clock.install();
  await start(page, { mode: 'auto' });
  await page.locator('#chatAttach').click();
  const opener = await root(page).locator('[data-key="approvals"]').boundingBox();
  await page.mouse.move(opener.x + opener.width / 2, opener.y + opener.height / 2);
  await expect(sub(page)).toBeVisible();
  const target = await row(page, 'ask').boundingBox();
  // From here the page's time moves only as the test says: the way is that of a hand also on a busy machine, where a step of
  // the test takes longer than the menu waits for a resting pointer.
  await page.clock.pauseAt(await page.evaluate(() => Date.now()) + 1000);
  const from = { x: opener.x + opener.width / 2, y: opener.y + opener.height / 2 }, to = { x: target.x + 30, y: target.y + target.height / 2 };
  for (let step = 1; step <= 25; step++) { // at the speed of a slow hand, over "Ordner": longer than the delay that opens and closes
    await page.mouse.move(from.x + (to.x - from.x) * step / 25, from.y + (to.y - from.y) * step / 25);
    await page.clock.runFor(40);
  }
  await expect(row(page, 'ask')).toBeVisible();
  await page.clock.runFor(500);
  await expect(row(page, 'ask')).toBeVisible();
  // A pointer that rests on another row of the menu means that row.
  const files = await root(page).locator('[data-key="files"]').boundingBox();
  await page.mouse.move(files.x + 20, files.y + files.height / 2, { steps: 10 });
  await page.clock.runFor(500);
  await expect(sub(page)).toHaveCount(0);
});

test('keyboard only: open, go in, choose, and Escape steps back to the button', async ({ page }) => {
  const state = await start(page, { mode: 'auto' });
  await page.locator('#chatAttach').focus();
  await page.keyboard.press('Enter');
  await expect(root(page).locator('[data-key="files"]')).toBeFocused();
  await page.keyboard.press('End');
  await page.keyboard.press('ArrowRight');
  await expect(row(page, 'auto')).toBeFocused(); // the chosen one
  await page.keyboard.press('Escape');
  await expect(root(page).locator('[data-key="approvals"]')).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('Enter');
  await expect.poll(() => state.sent).toEqual([{ approvalMode: 'ask' }]);
  await expect(page.locator('#chatAttach')).toBeFocused();
  await expect(page.locator('#chatAttach')).toHaveAttribute('aria-expanded', 'false');
});

test('narrow window: the modes cover the menu with a row back on top', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 720 });
  await start(page, { mode: 'all' });
  await page.locator('#chatAttach').click();
  await root(page).locator('[data-key="approvals"]').click();
  await expect(sub(page)).toHaveAttribute('data-placement', 'over');
  const box = await sub(page).boundingBox();
  expect(box.x).toBeGreaterThanOrEqual(8);
  expect(box.x + box.width).toBeLessThanOrEqual(367);
  await sub(page).locator('[data-back]').click();
  await expect(sub(page)).toHaveCount(0);
  await expect(root(page)).toBeVisible();
});

test('settings: the default is chosen from three rows, saved at once and put back when it fails', async ({ page }) => {
  const state = await start(page, { mode: 'auto' });
  await settings(page);
  const modes = page.getByRole('radiogroup', { name: 'Standard für neue Orbis' }).getByRole('radio');
  await expect(modes).toHaveCount(3);
  await expect(modes.nth(1)).toHaveAttribute('aria-checked', 'true');
  await expect(modes.nth(2)).toContainText('Auch Logins auf unbekannten Websites laufen ohne Frage');
  await modes.nth(2).click();
  await expect(modes.nth(2)).toHaveAttribute('aria-checked', 'true');
  await expect.poll(() => state.settings).toEqual([{ approvalMode: 'all' }]);
  await page.keyboard.press('ArrowUp'); // arrows choose, as in every radio group
  await expect(modes.nth(1)).toBeFocused();
  await expect.poll(() => state.settings.length).toBe(2);
  state.fail = true;
  await modes.nth(0).click();
  await expect(page.locator('#settingsContent > .st-error')).toBeVisible();
  await expect(modes.nth(1)).toHaveAttribute('aria-checked', 'true');
  expect(state.sent).toEqual([]); // the Orbis that exist keep theirs
  expect(state.errors).toEqual([]);
});

test('settings: an exception is one click in and one click out', async ({ page, request }) => {
  for (const rule of await (await request.get('/api/approval-rules')).json()) await request.delete(`/api/approval-rules/${rule.id}`);
  const state = await start(page);
  await settings(page);
  const list = page.locator('[data-anchor="rules"]'), rows = list.locator('.st-row');
  await expect(rows).toHaveCount(1);
  await expect(rows).toContainText('Geld ausgeben');
  await list.getByRole('button', { name: 'Endgültig löschen' }).click();
  await expect(rows).toHaveCount(2);
  await expect(list.locator('[data-except="loeschen"]')).toHaveCount(0);
  expect(await (await request.get('/api/approval-rules')).json()).toMatchObject([{ reason: 'loeschen', mode: 'ask' }]);
  await list.locator('#settingsRuleContains').fill('Gmail');
  await list.locator('#settingsRuleContains').press('Enter');
  await expect(rows).toHaveCount(3);
  await list.getByRole('button', { name: 'Gmail entfernen' }).click();
  await expect(rows).toHaveCount(2);
  await expect(list.locator('[data-except-app="Gmail"]')).toBeVisible(); // one click brings it back
  await list.getByRole('button', { name: 'Endgültig löschen entfernen' }).click();
  await expect(rows).toHaveCount(1);
  await expect.poll(async () => (await (await request.get('/api/approval-rules')).json()).length).toBe(0);
  expect(state.errors).toEqual([]);
});

test('the Orbi editor leaves the mode to the chat', async ({ page }) => {
  await start(page, { mode: 'ask' });
  await page.locator('#chatMore').click();
  await page.getByRole('menuitem', { name: 'Bearbeiten' }).click();
  await expect(page.locator('#orbiName')).toBeVisible();
  await expect(page.locator('#orbiEditor')).not.toContainText('Freigaben');
  await page.locator('#orbiJob').fill('Hilft beim Testen');
  const saved = page.waitForRequest(request => request.method() === 'PATCH' && request.url().endsWith(`/api/bots/${bot.id}`));
  await page.locator('#orbiSave').click();
  expect((await saved).postDataJSON()).not.toHaveProperty('approvalMode');
});
