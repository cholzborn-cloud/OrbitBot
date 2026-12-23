import { expect, test } from '@playwright/test';
import { openPanel } from './helpers.js';

// Approvals, dialogs and menus: no "Immer erlauben" for risky reasons, one dialog, one menu, takeover from the
// server, group history paging. They run against the real orbitbotd with throwaway data; server answers are
// faked with page.route() where the server does not produce them yet.

test.describe.configure({ mode: 'serial' });

const json = (body, status = 200) => ({ status, contentType: 'application/json', body: JSON.stringify(body) });
let bots = [];

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  bots = await (await request.get('/api/bots')).json();
  for (const name of ['Orbi', 'Nova', 'Romy']) {
    if (bots.length >= 3) break;
    if (!bots.some(bot => bot.name === name)) await request.post('/api/bots', { data: { name } });
    bots = await (await request.get('/api/bots')).json();
  }
});

async function start(page, hash = '') {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.goto(`/${hash}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  return errors;
}
const settings = (page, name) => page.evaluate(target => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: target }, cancelable: true })), name);
const approval = (id, reason) => ({ id, botId: bots[0].id, role: 'bot', text: `Freigabe ${reason}`, at: Date.now(), card: { kind: 'approval', status: 'pending', reason, label: reason, approvalId: `ap-${id}` } });

test('approval cards: "Immer erlauben" is not offered for money, deletion, messages, publishing and system changes', async ({ page }) => {
  const reasons = ['geld', 'loeschen', 'nachricht', 'veroeffentlichen', 'system', 'geheimnis', 'dauerhaft'];
  const list = reasons.map((reason, index) => approval(9000 + index, reason));
  await page.route(url => url.pathname === `/api/bots/${bots[0].id}/messages` && !url.search, route => route.fulfill(json(list)));
  const errors = await start(page, `#bot=${bots[0].id}`);
  const cards = page.locator('#chatColumn .approval-card.chat-approval');
  await expect(cards).toHaveCount(reasons.length);
  for (const [index, reason] of reasons.entries()) {
    const always = cards.nth(index).locator('[data-approval="always"]');
    await expect(always, reason).toHaveCount(['geheimnis', 'dauerhaft'].includes(reason) ? 1 : 0);
    await expect(cards.nth(index).locator('[data-approval="allow"]'), reason).toHaveCount(1); // "Erlauben" (once) stays
  }
  expect(errors).toEqual([]);
});

test('Freigaben: one field adds an "ask first" rule for every Orbi', async ({ page, request }) => {
  const errors = await start(page);
  await settings(page, 'security');
  const form = page.locator('#settingsRule');
  await expect(form.locator('input')).toHaveCount(1);
  await expect(form.locator('orbit-cell-select')).toHaveCount(0);
  await form.locator('input').fill('Gmail');
  await form.getByRole('button', { name: 'Hinzufügen' }).click();
  await expect(page.locator('[data-anchor="rules"] .st-row', { hasText: 'Gmail' })).toBeVisible();
  const rule = (await (await request.get('/api/approval-rules')).json()).find(item => item.contains === 'Gmail');
  expect(rule).toMatchObject({ mode: 'ask', reason: 'dauerhaft' });
  expect(rule.botId ?? null).toBe(null);
  await request.delete(`/api/approval-rules/${rule.id}`);
  await expect(page.locator('[data-anchor="rules"] .st-row').first()).toContainText('Geld ausgeben'); // money always asks
  expect(errors).toEqual([]);
});

test('Freigaben: a new rule shows from the save\'s answer, even when the list reloads slowly', async ({ page, request }) => {
  const errors = await start(page);
  await settings(page, 'security');
  let added = false;
  await page.route('**/api/approval-rules', async route => {
    if (route.request().method() === 'POST') { added = true; return route.continue(); }
    if (added) await new Promise(resolve => setTimeout(resolve, 8000)); // a busy server
    return route.continue();
  });
  const form = page.locator('#settingsRule');
  await form.locator('input').fill('Slack');
  await form.getByRole('button', { name: 'Hinzufügen' }).click();
  await expect(page.locator('[data-anchor="rules"] .st-row', { hasText: 'Slack' })).toBeVisible({ timeout: 3000 });
  await expect(form.locator('input')).toHaveValue('');
  const rule = (await (await request.get('/api/approval-rules')).json()).find(item => item.contains === 'Slack');
  await page.unroute('**/api/approval-rules');
  await request.delete(`/api/approval-rules/${rule.id}`);
  expect(errors).toEqual([]);
});

test('dialogs: one implementation, Tab never leaves the dialog and focus comes back (vault, Orbi editor, group editor)', async ({ page }) => {
  const errors = await start(page);
  const trapped = async name => {
    for (let index = 0; index < 12; index++) {
      await page.keyboard.press('Tab');
      expect(await page.evaluate(() => !!document.activeElement?.closest('.modal')), `${name}, Tab ${index + 1}`).toBe(true);
    }
  };
  await settings(page, 'vault');
  await page.getByRole('button', { name: 'Neuer Eintrag' }).click();
  await expect(page.locator('#vault')).toBeVisible();
  await trapped('vault');
  await page.keyboard.press('Escape');
  await expect(page.locator('#vault')).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Neuer Eintrag' })).toBeFocused(); // back where it came from
  await page.keyboard.press('Escape'); // closes the settings page
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-orbi-editor')));
  await expect(page.locator('#orbiEditor')).toBeVisible();
  await trapped('Orbi editor');
  await page.keyboard.press('Escape');
  await expect(page.locator('#orbiEditor')).toHaveCount(0);
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-group-editor')));
  await expect(page.locator('#orbisGroupEditor')).toBeVisible();
  await trapped('group editor');
  await page.keyboard.press('Escape');
  await expect(page.locator('#orbisGroupEditor')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('context menu: one menu look, arrows move, the group submenu hangs from it, Escape closes step by step', async ({ page }) => {
  const errors = await start(page);
  const menu = page.locator('#orbisMenu');
  await expect(async () => { // the sidebar may still be drawing on a slow machine: try the right-click again
    await page.locator(`#sidebar [aria-label^="${bots[0].name}"]`).first().click({ button: 'right', timeout: 3000 }); // an Orbi (a group's menu has no group submenu)
    await expect(menu).toBeVisible({ timeout: 3000 });
  }).toPass({ timeout: 15000 });
  const first = await page.evaluate(() => document.activeElement?.dataset?.key);
  await page.keyboard.press('ArrowDown');
  expect(await page.evaluate(() => document.activeElement?.dataset?.key)).not.toBe(first);
  const sub = page.locator('#orbisSubmenu');
  await expect(async () => { // keyboard: the submenu opens and takes the focus (try again if the sidebar redraws the menu meanwhile)
    await menu.locator('[data-key="groups"]').focus();
    await page.keyboard.press('ArrowRight');
    await expect(sub).toBeVisible({ timeout: 2000 });
  }).toPass({ timeout: 15000 });
  await expect(menu).toBeVisible(); // the parent stays open under its submenu
  await page.waitForTimeout(400); // the entrance animation scales the boxes a little
  const box = [await menu.boundingBox(), await sub.boundingBox()];
  expect(box[1].x).toBeGreaterThanOrEqual(box[0].x + box[0].width - 1); // right of it (WebKit rounds the scaled boxes by a fraction of a pixel)
  await page.keyboard.press('Escape');
  await expect(page.locator('#orbisSubmenu')).toHaveCount(0);
  await expect(menu).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('.context-menu__popover:not([data-exiting])')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('computer dialog: "Zurückgeben" comes from the server flag, also after a reload (WJ-09)', async ({ page }) => {
  const taken = true;
  await page.route(url => url.pathname === '/api/state', async route => {
    const response = await route.fetch();
    const state = await response.json();
    state.bots = state.bots.map(bot => ({ ...bot, takeover: taken }));
    await route.fulfill(json(state));
  });
  const calls = [];
  await page.route(url => /\/api\/bots\/[^/]+\/takeover$/.test(url.pathname), route => { calls.push(route.request().postDataJSON()); return route.fulfill(json({ ok: true })); });
  const errors = await start(page);
  await page.locator('#pill').click();
  await page.locator('#orbisComputerCard').click();
  await expect(page.locator('#orbisComputer')).toBeVisible();
  await expect(page.locator('#finishTakeover')).toBeVisible();
  await expect(page.locator('#takeoverBtn')).toBeHidden();
  await page.keyboard.press('Escape'); // closing the window gives the control back
  await expect(page.locator('#orbisComputer')).toHaveCount(0);
  await expect.poll(() => calls).toEqual([{ on: false }]);
  expect(errors).toEqual([]);
});

test('group chat: "Ältere Nachrichten laden" pages back with before/limit like a direct chat', async ({ page, request }) => {
  const group = await (await request.post('/api/groups', { data: { name: 'Seiten', members: [bots[0].id, bots[1].id] } })).json();
  const message = id => ({ id, groupId: group.id, sender: bots[0].id, role: 'bot', text: `Nachricht ${id}`, at: Date.now() - (1000 - id) * 1000 });
  const urls = [];
  await page.route(url => url.pathname === `/api/groups/${group.id}/messages`, route => {
    const url = new URL(route.request().url());
    if (route.request().method() !== 'GET') return route.continue();
    urls.push(url.search);
    return route.fulfill(json(url.searchParams.get('before') ? [message(1), message(2)] : Array.from({ length: 200 }, (_, index) => message(index + 101))));
  });
  try {
    const errors = await start(page, `#group=${group.id}`);
    const more = page.locator('#chatColumn [data-load-more]');
    await expect(more).toBeVisible();
    // evaluate: the feed re-pins to the bottom while Playwright scrolls the far-away button into view (WebKit).
    // Retried: a store update can redraw the feed and swap the button right under the first click.
    await expect(async () => {
      if (!urls.some(search => /before=/.test(search))) await more.evaluate(button => button.click(), null, { timeout: 1000 });
      expect(urls.some(search => /before=101/.test(search) && /limit=200/.test(search))).toBe(true);
    }).toPass({ timeout: 10_000 });
    await expect(more).toHaveCount(0); // a page of 2 is the last one
    await expect(page.locator('#chatColumn')).toContainText('Nachricht 1');
    expect(errors).toEqual([]);
  } finally {
    await request.delete(`/api/groups/${group.id}`); // a leftover group would change the group tests that follow
  }
});

test('group chat: opening a group with unread messages tells the server it was read (P3)', async ({ page, request }) => {
  const group = await (await request.post('/api/groups', { data: { name: 'Ungelesen', members: [bots[0].id, bots[1].id] } })).json();
  try {
    // Like the server: two unread until the page says it read them. A snapshot after the read (the first stream open
    // reloads the list) then counts none, so the page has no reason to say it again.
    const reads = [];
    await page.route(url => url.pathname === '/api/groups', async route => {
      if (route.request().method() !== 'GET') return route.continue();
      const list = await (await route.fetch()).json();
      return route.fulfill(json(list.map(entry => entry.id === group.id ? { ...entry, unread: reads.length ? 0 : 2 } : entry)));
    });
    await page.route(url => url.pathname === `/api/groups/${group.id}/read`, route => { reads.push(route.request().method()); return route.fulfill(json({ ok: true })); });
    const errors = await start(page, `#group=${group.id}`);
    await expect.poll(() => reads).toEqual(['POST']);
    expect(errors).toEqual([]);
  } finally {
    await request.delete(`/api/groups/${group.id}`); // a leftover group would change the delete dialogs of orbi-menu.spec.js
  }
});

test('every segmented control carries the one moving slider (panel tabs, file filter, editor tabs, settings pills)', async ({ page }) => {
  const errors = await start(page);
  const indicator = locator => locator.locator('.segment__indicator');
  await openPanel(page); // the panel opens
  await expect(indicator(page.locator('#tabs'))).toHaveCount(1);
  const before = await indicator(page.locator('#tabs')).evaluate(element => element.getBoundingClientRect().left);
  await page.locator('#tabs [data-t="bibliothek"]').click();
  await expect.poll(() => indicator(page.locator('#tabs')).evaluate(element => element.getBoundingClientRect().left)).not.toBe(before); // it moved
  await expect(indicator(page.locator('.oo-file-filter'))).toHaveCount(1);
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-orbi-editor')));
  await expect(page.locator('#orbiEditor .oo-columns')).toHaveCount(1);
  await page.keyboard.press('Escape');
  await settings(page, 'appearance');
  const pills = page.locator('#settingsContent .segment.st-pills');
  expect(await pills.count()).toBeGreaterThan(0);
  for (let index = 0; index < await pills.count(); index++) await expect(indicator(pills.nth(index))).toHaveCount(1);
  await page.locator('#settingsContent [data-close-settings], .st-back').first().click().catch(() => {});
  expect(await page.locator('.segment:not(:has(.segment__indicator)), [role="tablist"]:not(.segment):not(:has(> .tab-slider))').count()).toBe(0);
  expect(errors).toEqual([]);
});

test('a real server error carries its code and reads as German in the page (a "never allow" rule is refused)', async ({ page }) => {
  const errors = await start(page);
  const result = await page.evaluate(async () => {
    const app = await import('/assets/core/app.js'), ui = await import('/assets/core/ui.js');
    try { await app.api('approval-rules', 'POST', { reason: 'geld', mode: 'allow' }, true); return null; }
    catch (error) { return { status: error.status, code: error.code, german: ui.germanError(error) }; }
  });
  expect(result).toEqual({ status: 400, code: 'allow_rule_not_possible', german: 'Für Geld, Löschen, Nachrichten, Veröffentlichen und Konto-Einstellungen gibt es kein „Immer erlauben“. Nutze „Zuerst fragen“.' });
  expect(errors).toEqual([]);
});

test('sidebar and panel toggles end in the right layout (the glide is transform-only, nothing breaks)', async ({ page }) => {
  const errors = await start(page);
  const main = page.locator('.main');
  const widthBefore = (await main.boundingBox()).width;
  await page.locator('#toggleSide').click();
  await expect(page.locator('body.mini')).toHaveCount(1);
  await expect.poll(async () => (await main.boundingBox()).width, { timeout: 3000 }).toBeGreaterThan(widthBefore + 100);
  await page.locator('#toggleSide').click();
  await expect(page.locator('body.mini')).toHaveCount(0);
  await expect.poll(async () => Math.round((await main.boundingBox()).width), { timeout: 3000 }).toBe(Math.round(widthBefore));
  await openPanel(page);
  await expect(page.locator('body.panel')).toHaveCount(1);
  await page.locator('#closeRight').click();
  await expect(page.locator('body.panel')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('a narrow window floats the panel over the chat instead of squeezing the chat (D15)', async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 640 });
  const errors = await start(page);
  await openPanel(page);
  await expect(page.locator('body.panel.panel-over')).toHaveCount(1);
  await page.setViewportSize({ width: 1440, height: 900 });
  await expect(page.locator('body.panel-over')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('chat menus (model picker, message menu) are one popover each: visible while open, hidden after Escape', async ({ page }) => {
  const message = { id: 8001, botId: bots[0].id, role: 'bot', text: 'Hallo, ich bin da.', at: Date.now() };
  await page.route(url => url.pathname === `/api/bots/${bots[0].id}/messages` && !url.search, route => route.fulfill(json([message])));
  const errors = await start(page, `#bot=${bots[0].id}`);
  await page.locator('#chatModel').click();
  await expect(page.locator('#chatModelMenu')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('#chatModelMenu')).toBeHidden();
  await page.locator('#chatColumn [data-message-id="8001"]').first().click({ button: 'right' });
  const menu = page.locator('#chatMessageMenu');
  await expect(menu).toBeVisible();
  await expect(menu.locator('[data-menu-reaction]')).toHaveCount(6);
  await expect(menu.locator('.emoji-reaction-button')).toHaveCount(0);
  await expect(menu.getByRole('menuitem', { name: 'Antworten' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(menu).toBeHidden();
  expect(errors).toEqual([]);
});
