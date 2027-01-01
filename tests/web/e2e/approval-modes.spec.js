import { expect, test } from '@playwright/test';
import { chooseOption } from './helpers.js';

// The three approval modes (ADR 33) in the settings and beside the plus, and the plus menu itself. The mode itself is mocked, so the spec holds with and without the server's half.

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
  const withMode = item => (item.id === bot.id ? { ...item, approvalMode: state.mode, approvalModeOwn: false } : item);
  await page.route(url => ['/api/bots', '/api/state'].includes(url.pathname), async route => {
    if (route.request().method() !== 'GET') return route.continue();
    const response = await route.fetch(), body = await response.json();
    return route.fulfill({ response, json: Array.isArray(body) ? body.map(withMode) : { ...body, ...(body.bots ? { bots: body.bots.map(withMode) } : {}) } });
  });
  await page.route(url => url.pathname === `/api/bots/${bot.id}`, async route => {
    const body = route.request().method() === 'PATCH' ? route.request().postDataJSON() : {};
    if (!('approvalMode' in body)) return route.continue();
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
const root = page => page.locator('.context-menu__popover:not([data-exiting])');
const settings = page => page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'security' }, cancelable: true })));

/** Gives the Orbi its row under "own rule". */
async function pick(page) {
  await page.locator('#sec-add').click();
  await page.locator(`[data-action="own-add"][data-bot="${bot.id}"]`).click();
}
/** The row of the Orbi in Settings > Freigaben. */
const own = page => page.locator(`#approval-${bot.id}`);

test('plus menu: files, folder, mention and plugins; both of the last write an "@" at the caret', async ({ page }) => {
  const state = await start(page);
  await page.route('**/api/plugins?connected=1**', route => route.fulfill(json({ plugins: [{ name: 'Notion', slug: 'notion' }] })));
  await page.locator('#chatInput').fill('Frag Abend');
  await page.locator('#chatInput').evaluate(input => input.setSelectionRange(4, 4));
  await page.locator('#chatAttach').click();
  await expect(root(page).locator('.menu-item [data-slot="label"]')).toHaveText(['Dateien hinzufügen', 'Ordner hinzufügen', 'Erwähnen', 'Plugins']); // no approvals
  await root(page).locator('[data-key="mention"]').click();
  await expect(page.locator('#chatInput')).toHaveValue('Frag @ Abend');
  await expect(page.locator('#chatInput')).toBeFocused();
  await expect(page.locator('#chatMentions small').first()).toHaveText('Orbis');
  await page.locator('#chatMentions [data-mention]').first().click();
  await expect(page.locator('#chatInput')).toHaveValue(/^Frag @\S+ {2}Abend$/);
  await page.locator('#chatInput').fill('');
  await page.locator('#chatAttach').click();
  await root(page).locator('[data-key="plugin"]').click();
  await expect(page.locator('#chatInput')).toHaveValue('@');
  await expect(page.locator('#chatMentions small').first()).toHaveText('Plugins');
  await page.locator('#chatMentions [data-mention="Notion"]').click();
  await expect(page.locator('#chatInput')).toHaveValue('@Notion ');
  expect(state.errors).toEqual([]);
});

test('Mac app: one row takes files and folders, and what comes without a path is a file', async ({ page }) => {
  await page.addInitScript(() => { window.__TAURI__ = { core: { invoke: async () => null }, event: { listen: async () => () => {} } }; });
  await start(page);
  await page.locator('#chatAttach').click();
  await expect(root(page).locator('.menu-item [data-slot="label"]')).toHaveText(['Dateien oder Ordner hinzufügen', 'Erwähnen', 'Plugins']);
  await page.keyboard.press('Escape');
  await page.locator('#chatFolder').evaluate(input => {
    const transfer = new DataTransfer(), inside = new File(['b'], 'b.txt');
    Object.defineProperty(inside, 'webkitRelativePath', { value: 'Mappe/b.txt' });
    Object.defineProperty(input, 'files', { value: [new File(['a'], 'einzeln.txt'), inside], configurable: true });
    input.dispatchEvent(new Event('change'));
    return transfer;
  });
  await expect(page.locator('#chatAttachments .chat-attachment')).toHaveCount(2);
  await expect(page.locator('#chatAttachments')).toContainText('einzeln.txt');
  await expect(page.locator('#chatAttachments')).toContainText('Mappe');
});

test('settings: every Orbi has its own mode; the sign beside the plus follows before the server answered', async ({ page }) => {
  const state = await start(page, { mode: 'auto', wait: 800 });
  await expect(page.locator('#chatMode')).toBeHidden();
  await settings(page);
  await expect(own(page)).toHaveCount(0); // no own rule, no row
  await pick(page);
  await expect.poll(() => own(page).evaluate(el => el.value)).toBe('standard');
  await chooseOption(page, `#approval-${bot.id}`, 'all');
  await expect(page.locator('#chatMode')).not.toHaveAttribute('hidden', '', { timeout: 500 });
  await expect.poll(() => state.sent).toEqual([{ approvalMode: 'all' }]);
  await page.locator('[data-close-settings]').click();
  await expect(page.locator('#chatMode')).toHaveAccessibleName(/Alles erlauben, fragt nur bei Geld/);
  // The sign opens the three modes directly.
  await page.locator('#chatMode').click();
  await expect(root(page).locator('[role="menuitemradio"] [data-slot="label"]')).toHaveText(['Nachfragen', 'Auto', 'Alles erlauben']);
  const saved = page.waitForResponse(response => response.request().method() === 'PATCH' && response.request().postDataJSON()?.approvalMode === 'ask');
  await root(page).locator('[data-key="mode:ask"]').click();
  await expect(page.locator('#chatMode')).toBeHidden();
  await saved; // a page closed while the answer is still held back lets the save through to the server, and the next specs find an Orbi that asks
  expect(state.sent).toHaveLength(2);
  expect(state.errors).toEqual([]);
});

test('a failed save puts the old mode back and says so', async ({ page }) => {
  const state = await start(page, { mode: 'auto', fail: true });
  await settings(page);
  await pick(page);
  await chooseOption(page, `#approval-${bot.id}`, 'all');
  await expect(page.locator('#toast')).toContainText('Freigaben nicht geändert');
  await expect.poll(() => own(page).evaluate(el => el.value)).toBe('standard');
  await expect(page.locator('#chatMode')).toHaveAttribute('hidden', '');
  expect(state.errors).toEqual([]);
});

test('a group chat has no sign', async ({ page }) => {
  await start(page, { mode: 'all', hash: `#group=${group.id}` });
  await expect(page.locator('#chatMode')).toBeHidden();
});

test('settings: the default is one of three tiles, the Orbis show it as "Standard" or their own mode, with a way back', async ({ page }) => {
  const state = await start(page, { mode: 'auto' });
  await settings(page);
  const standard = page.locator('.st-mode[aria-checked="true"]');
  await expect(standard).toHaveAttribute('data-mode', 'auto');
  await expect(page.getByRole('radiogroup', { name: 'Standard für deine Orbis' }).getByRole('radio')).toHaveText([/^\s*Nachfragen/, /^\s*Auto/, /^\s*Alles erlauben/]);
  await expect(own(page)).toHaveCount(0);
  await page.locator('.st-mode[data-mode="all"]').click();
  await expect.poll(() => state.settings).toEqual([{ approvalMode: 'all' }]);
  await pick(page);
  await expect(page.locator(`#approval-${bot.id} .select__trigger`)).toContainText('Standard (Alles erlauben)');
  // Its own mode, and back to the standard with null.
  // The Orbi has no own rule yet: it is added first, then chosen.
  await chooseOption(page, `#approval-${bot.id}`, 'ask');
  await expect.poll(() => state.sent).toEqual([{ approvalMode: 'ask' }]);
  await chooseOption(page, `#approval-${bot.id}`, 'standard');
  await expect.poll(() => state.sent.length).toBe(2);
  expect(state.sent[1]).toEqual({ approvalMode: null });
  await expect(own(page)).toHaveCount(0); // back to the standard: the row goes
  await expect(page.locator('#sec-add')).toBeFocused(); // and the keyboard goes on from the line below it
  // Escape folds the picker before it closes the settings.
  await page.locator('#sec-add').click();
  await expect(page.locator('#sec-add')).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.locator('[data-action="own-add"]')).toHaveCount(0);
  await expect(page.locator('#settingsWindow')).toHaveClass(/\bopen\b/);
  // Also from a field's button inside an unfolded line.
  await page.locator('#sec-apps').click();
  await page.locator('#settingsRule button').focus();
  await page.keyboard.press('Escape');
  await expect(page.locator('#settingsRule')).toHaveCount(0);
  await expect(page.locator('#sec-apps')).toBeFocused();
  await expect(page.locator('#settingsWindow')).toHaveClass(/\bopen\b/);
  state.fail = true;
  await page.locator('.st-mode[data-mode="ask"]').click();
  await expect(page.locator('#settingsContent > .st-error')).toBeVisible();
  await expect(standard).toHaveAttribute('data-mode', 'all');
  expect(state.errors).toEqual([]);
});

test('settings: an own rule set in another window gets its row here, and loses it again', async ({ page, request }) => {
  const before = (await (await request.get('/api/bots')).json()).find(item => item.id === bot.id);
  await request.patch(`/api/bots/${bot.id}`, { data: { approvalMode: null } });
  try {
    await page.goto('/');
    await expect(page.locator('#connection')).toHaveText(/Live/);
    await settings(page);
    await expect(page.locator('#sec-apps')).toBeVisible(); // the page has loaded all it needs
    await expect(own(page)).toHaveCount(0);
    await request.patch(`/api/bots/${bot.id}`, { data: { approvalMode: 'all' } });
    await expect(page.locator(`#approval-${bot.id} .select__trigger`)).toContainText('Alles erlauben');
    await request.patch(`/api/bots/${bot.id}`, { data: { approvalMode: null } });
    await expect(own(page)).toHaveCount(0);
    // The same for a rule that was chosen in this window.
    await pick(page);
    const saved = page.waitForResponse(response => response.request().method() === 'PATCH' && response.url().endsWith(`/api/bots/${bot.id}`));
    await chooseOption(page, `#approval-${bot.id}`, 'all');
    await saved;
    await expect(page.locator(`#approval-${bot.id} .select__trigger`)).toContainText('Alles erlauben');
    await request.patch(`/api/bots/${bot.id}`, { data: { approvalMode: null } });
    await expect(own(page)).toHaveCount(0);
  } finally {
    await request.patch(`/api/bots/${bot.id}`, { data: { approvalMode: before.approvalModeOwn ? before.approvalMode : null } });
  }
});

test('settings: the arrow keys only move along the three modes, Space chooses, and the full sentence follows', async ({ page }) => {
  const state = await start(page);
  await settings(page);
  const tile = id => page.locator(`.st-mode[data-mode="${id}"]`);
  await tile('auto').focus();
  await page.keyboard.press('ArrowRight');
  await expect(tile('all')).toBeFocused();
  await page.keyboard.press('ArrowRight'); // around the end
  await expect(tile('ask')).toBeFocused();
  await page.keyboard.press('End');
  await expect(tile('all')).toBeFocused();
  await expect(page.locator('#sec-add')).toBeVisible(); // before the Orbis are loaded nothing follows
  await page.keyboard.press('Tab'); // on to what follows, not back to the start of the settings
  expect(await page.evaluate(() => { const tiles = document.querySelector('.st-modes'), at = document.activeElement; return !tiles.contains(at) && !!(tiles.compareDocumentPosition(at) & Node.DOCUMENT_POSITION_FOLLOWING); })).toBe(true);
  await page.keyboard.press('Shift+Tab');
  await expect(tile('auto')).toBeFocused(); // from outside, the chosen one
  await page.keyboard.press('Home');
  await expect(tile('ask')).toBeFocused();
  await expect(tile('auto')).toHaveAttribute('aria-checked', 'true');
  expect(state.settings).toEqual([]); // passing "Alles erlauben" must not allow everything
  await page.keyboard.press('Space');
  await expect(tile('ask')).toHaveAttribute('aria-checked', 'true');
  await expect(tile('ask')).toBeFocused();
  await expect(page.locator('#modeLine')).toHaveText('Deine Orbis fragen vor jedem riskanten Schritt.');
  await expect.poll(() => state.settings).toEqual([{ approvalMode: 'ask' }]);
  expect(state.errors).toEqual([]);
});

test('settings: an exception is one switch, an app rule one field', async ({ page, request }) => {
  for (const rule of await (await request.get('/api/approval-rules')).json()) await request.delete(`/api/approval-rules/${rule.id}`);
  const state = await start(page);
  await settings(page);
  await page.locator('#sec-apps').click();
  const toggle = page.locator('#settingsContent input[data-toggle="except.loeschen"]');
  await expect(toggle).not.toBeChecked();
  await toggle.evaluate(input => input.click());
  await expect(toggle).toBeChecked();
  await expect.poll(async () => await (await request.get('/api/approval-rules')).json()).toMatchObject([{ reason: 'loeschen', mode: 'ask' }]);
  const apps = page.locator('[data-anchor="apps"]');
  await apps.locator('#settingsRuleContains').fill('Gmail');
  await apps.locator('#settingsRuleContains').press('Enter');
  await expect(apps.getByRole('button', { name: 'Gmail entfernen' })).toBeVisible();
  await expect(page.locator('#settingsContent .st-more')).toHaveCount(0); // no example chips
  await apps.getByRole('button', { name: 'Gmail entfernen' }).click();
  await expect(apps.getByRole('button', { name: 'Gmail entfernen' })).toHaveCount(0);
  await toggle.evaluate(input => input.click());
  await expect(toggle).not.toBeChecked();
  await expect.poll(async () => (await (await request.get('/api/approval-rules')).json()).length).toBe(0);
  expect(state.errors).toEqual([]);
});

test('the Orbi editor leaves the mode to the settings', async ({ page }) => {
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
