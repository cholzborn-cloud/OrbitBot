import { expect, test } from '@playwright/test';
import { PAY_CARD, showCards } from './helpers/on-mac.js';
import { openRoutines } from './helpers.js';

// The keyboard focus stays where the work goes on: after a choice on a pay card, a switch in the settings or of a routine,
// in the @ list, after closing the panel, and never below the fixed buttons of a dialog.

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  if (!bots.some(bot => bot.name === 'Orbi')) await request.post('/api/bots', { data: { name: 'Orbi' } });
});

async function start(page) {
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
}
const settings = (page, name) => page.evaluate(target => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: target }, cancelable: true })), name);

test('a card chosen with Enter keeps the focus on the card row: a second Enter never cancels the order', async ({ page }) => {
  const saved = n => ({ entryId: `c${n}`, label: 'Karte •••• 424' + n, brand: 'visa', last4: `424${n}` });
  const posts = [];
  await page.route('**/api/orders/**', route => { posts.push(new URL(route.request().url()).pathname); return route.fulfill({ status: 409, json: { error: 'x' } }); });
  await showCards(page, [{ ...PAY_CARD, savedCards: [1, 2, 3].map(saved), addressEntry: 'a1', addresses: [{ entryId: 'a1', text: 'Weg 1, Berlin' }, { entryId: 'a2', text: 'Weg 2, Berlin' }] }]);
  await start(page);
  const card = page.locator('form.chat-pay'), row = card.locator('[data-pay-pick="card"]'), option = value => card.locator(`[data-pay-option="card"][data-value="${value}"]`);
  for (const value of ['c2', 'c3', 'c1']) {
    await row.focus();
    await page.keyboard.press('Enter');
    await option(value).focus();
    await page.keyboard.press('Enter');
    await expect(row).toBeFocused();
    await expect(row).toContainText(`424${value[1]}`);
    await page.keyboard.press('Enter'); // the second Enter only opens the list again
    await expect(row).toHaveAttribute('aria-expanded', 'true');
    await page.keyboard.press('Enter');
  }
  await page.keyboard.press('Enter');
  await option('new').focus();
  await page.keyboard.press('Enter');
  await expect(card.locator('[data-pay="number"]')).toBeFocused();
  // An address the server refuses: the focus stays with the address, too.
  const address = card.locator('[data-pay-pick="address"]');
  await address.focus();
  await page.keyboard.press('Enter');
  await card.locator('[data-pay-option="address"][data-value="a2"]').focus();
  await page.keyboard.press('Enter');
  await expect(card.locator('.error')).toBeVisible();
  await expect(address).toBeFocused();
  expect(posts).toEqual(['/api/orders/o1/address']);
});

test('a switch in the settings keeps the focus, also when saving fails', async ({ page }) => {
  await start(page);
  await settings(page, 'general');
  const notify = page.locator('#settingsContent [data-toggle="notify"]'), motion = page.locator('#settingsContent [data-toggle="reduceMotion"]');
  await expect(notify).toBeAttached();
  const before = await notify.isChecked();
  const press = async () => { const saved = page.waitForResponse(response => /\/api\/settings$/.test(response.url()) && response.request().method() !== 'GET'); await page.keyboard.press('Space'); await saved; await page.waitForTimeout(200); };
  await notify.focus();
  await press();
  await expect(notify).toBeChecked({ checked: !before });
  await expect(notify).toBeFocused();
  await press(); // back to what it was
  await expect(notify).toBeChecked({ checked: before });
  await motion.focus();
  await page.route(url => url.pathname === '/api/settings', route => (route.request().method() === 'GET' ? route.fallback() : route.fulfill({ status: 500, json: { error: 'x' } })));
  const was = await motion.isChecked();
  await press();
  await expect(motion).toBeChecked({ checked: was });
  await expect(motion).toBeFocused();
});

test('the switch of a routine keeps the focus', async ({ page, request }) => {
  const bot = (await (await request.get('/api/bots')).json())[0];
  const routine = await (await request.post(`/api/bots/${bot.id}/routines`, { data: { name: 'Fokus', instruction: 'Gieße die Blumen.', cron: '0 8 * * *' } })).json();
  try {
    await page.goto(`/#bot=${bot.id}`);
    await openRoutines(page);
    const toggle = page.locator(`#rtAll [data-toggle="${routine.id}"]`);
    await toggle.focus();
    for (const on of [false, true]) {
      await page.keyboard.press('Space');
      await expect.poll(async () => (await (await request.get(`/api/bots/${bot.id}/routines`)).json()).find(item => item.id === routine.id).enabled).toBe(on);
      await page.waitForTimeout(200);
      await expect(toggle).toBeChecked({ checked: on });
      await expect(toggle).toBeFocused();
    }
  } finally { await request.delete(`/api/routines/${routine.id}`); }
});

test('the @ list follows the arrow keys and tells a screen reader the row', async ({ page }) => {
  await page.route(url => url.pathname === '/api/plugins', route => route.fulfill({ json: { composioConfigured: true, categories: [], nextCursor: null, plugins: [] } }));
  await page.route(url => url.pathname === '/api/state', async route => {
    const state = await (await route.fetch()).json();
    state.bots.push(...Array.from({ length: 12 }, (_, n) => ({ ...state.bots[0], id: `extra${n}`, name: `Extra${n}`, primary: false })));
    return route.fulfill({ json: state });
  });
  await start(page);
  const input = page.locator('#chatInput'), list = page.locator('#chatMentions');
  await input.click();
  await input.pressSequentially('@Extra');
  await expect(list.getByRole('option')).toHaveCount(12);
  for (let n = 0; n < 9; n++) await page.keyboard.press('ArrowDown');
  const on = list.locator('.on');
  await expect(on).toHaveText('Extra9');
  await expect(on).toHaveAttribute('aria-selected', 'true');
  await expect(input).toHaveAttribute('aria-activedescendant', await on.getAttribute('id'));
  const [row, box] = [await on.boundingBox(), await list.boundingBox()];
  expect(row.y).toBeGreaterThanOrEqual(box.y);
  expect(row.y + row.height).toBeLessThanOrEqual(box.y + box.height + 1);
  await page.keyboard.press('Escape');
  await expect(list).toBeHidden();
  expect(await input.getAttribute('aria-activedescendant')).toBeNull();
  await input.fill('');
});

test('closing the panel gives the focus back to the button that opens it, which says that it is closed', async ({ page }) => {
  await start(page);
  const pill = page.locator('#pill');
  if (await page.locator('body.panel').count()) await page.locator('#closeRight').click();
  await expect(pill).toHaveAttribute('aria-expanded', 'false');
  await pill.focus();
  await page.keyboard.press('Enter');
  await expect(pill).toHaveAttribute('aria-expanded', 'true');
  await page.locator('#closeRight').focus();
  await page.keyboard.press('Enter');
  await expect(page.locator('body.panel')).toHaveCount(0);
  await expect(pill).toHaveAttribute('aria-expanded', 'false');
  await expect(pill).toBeFocused();
});

test('in a low window no focused control of the Orbi dialog is below its fixed buttons', async ({ page, browserName }) => {
  await page.setViewportSize({ width: 720, height: 450 });
  await start(page);
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-orbi-editor', { detail: { botId: document.querySelector('#chatColumn').dataset.chatKey.split(':')[1] } })));
  const dialog = page.locator('.modal.open .dialog');
  await expect(dialog.locator('.dialog-footer')).toBeVisible();
  await page.waitForTimeout(500);
  const seen = new Set(), tab = browserName === 'webkit' ? 'Alt+Tab' : 'Tab'; // Safari reaches buttons with Alt+Tab only
  for (const key of [...Array(12).fill(tab), ...Array(12).fill(tab.replace('Tab', 'Shift+Tab'))]) {
    await page.keyboard.press(key);
    const { name, top, bottom, head, foot, fixed } = await dialog.evaluate(box => {
      const el = document.activeElement, rect = el.getBoundingClientRect(), footer = box.querySelector('.dialog-footer'), header = box.querySelector('.dialog-header');
      return { name: `${el.getAttribute('aria-label') || ''} ${el.id} ${el.textContent.slice(0, 20)}`, top: rect.top, bottom: rect.bottom, head: header.getBoundingClientRect().bottom, foot: footer.getBoundingClientRect().top, fixed: footer.contains(el) || header.contains(el) };
    });
    seen.add(name);
    if (fixed) continue;
    expect(bottom, `${key}: ${name}`).toBeLessThanOrEqual(foot + 1);
    expect(top, `${key}: ${name}`).toBeGreaterThanOrEqual(head - 1);
  }
  expect(seen.size).toBeGreaterThan(5);
});

test('a window opened from a menu gives the focus back to the button of that menu', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.locator('#sbProfile').focus();
  await page.keyboard.press('Enter');
  await expect(page.locator('#sbProfileMenu')).toBeVisible();
  await page.locator('#sbProfileMenu [data-key="new"]').focus();
  await page.keyboard.press('Enter');
  const dialog = page.getByRole('dialog', { name: /OrbitBot \d/ });
  await expect(dialog).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  await expect(page.locator('#sbProfile')).toBeFocused();
});

test('a save that fails gives the focus back to its button, and Tab stays in the dialog', async ({ page }) => {
  await start(page);
  await page.route('**/api/bots/*', route => route.request().method() === 'PATCH' ? route.fulfill({ status: 500, json: { error: 'x' } }) : route.continue());
  const { id } = (await (await page.request.get('/api/bots')).json()).find(bot => bot.name === 'Orbi');
  await page.evaluate(botId => window.dispatchEvent(new CustomEvent('orbit:open-orbi-editor', { detail: { botId } })), id);
  await page.locator('#orbiJob').fill('Geht nicht durch');
  await page.locator('#orbiSave').focus();
  await page.keyboard.press('Enter');
  await expect(page.locator('#orbiEditorError')).not.toBeEmpty();
  await expect(page.locator('#orbiSave')).toBeFocused();
  await page.keyboard.press('Tab');
  expect(await page.evaluate(() => !!document.activeElement.closest('.dialog'))).toBe(true);
});
