import { expect, test } from '@playwright/test';
import { chooseOption } from './helpers.js';

// Settings findings of the step 8 user test (bundle "einstellungen"). Against the real orbitbotd with throwaway data.

test.describe.configure({ mode: 'serial' });

async function start(page) {
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
}
const settings = (page, name) => page.evaluate(target => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: target, anchor: null }, cancelable: true })), name);
const window_ = page => page.locator('#settingsWindow');

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
});

test('Escape in a text field leaves only the field; the next Escape closes the settings', async ({ page }) => {
  await start(page);
  await settings(page, 'security');
  await page.locator('#sec-apps').click();
  const field = page.locator('#settingsRuleContains');
  await field.fill('Nur ein Entwurf');
  await field.press('Escape');
  await expect(window_(page)).toHaveClass(/\bopen\b/);
  await expect(field).not.toBeFocused();
  await page.keyboard.press('Escape');
  await expect(window_(page)).not.toHaveClass(/\bopen\b/);
});

test('a reload keeps the open settings page', async ({ page }) => {
  await start(page);
  await settings(page, 'skills');
  await expect(window_(page)).toHaveClass(/\bopen\b/);
  await page.reload();
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(window_(page)).toHaveClass(/\bopen\b/);
  await expect(window_(page)).toHaveAttribute('data-page', 'skills');
  // Closed settings stay closed over a reload.
  await page.keyboard.press('Escape');
  await expect(window_(page)).not.toHaveClass(/\bopen\b/);
  await page.reload();
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(page.locator('#settingsWindow.open')).toHaveCount(0);
});

test('the same "Vorher fragen" rule is added once', async ({ page, request }) => {
  await start(page);
  await settings(page, 'security');
  await page.locator('#sec-apps').click();
  const field = page.locator('#settingsRuleContains'), add = page.locator('#settingsRule [type="submit"]');
  const rows = page.locator('#settingsContent .st-fold-body .st-row', { hasText: 'E2E-Doppelt' });
  await field.fill('E2E-Doppelt');
  await add.click();
  await expect(rows).toHaveCount(1);
  await field.fill('e2e-doppelt');
  await add.click();
  await expect(field).toHaveValue('');
  await expect(rows).toHaveCount(1);
  const rules = (await (await request.get('/api/approval-rules')).json()).filter(rule => rule.contains?.toLowerCase() === 'e2e-doppelt');
  expect(rules).toHaveLength(1);
  for (const rule of rules) await request.delete(`/api/approval-rules/${rule.id}`);
});

test('Nutzung shows one measure, the costs: a program without reported costs is named, its tasks are only counted', async ({ page }) => {
  const now = Date.now();
  const run = (harness, costUsd) => ({ botId: 'x', harness, startedAt: now - 3600000, durationMs: 1000, inputTokens: 1200, outputTokens: 300, costUsd, status: 'done' });
  let body = { runs: [run('codex', null)], providers: [{ harness: 'codex', runs: 1, inputTokens: 1200, outputTokens: 300, costUsd: null, limit: null }] };
  await page.route('**/api/usage?*', route => route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(body) }));
  await start(page);
  await settings(page, 'usage');
  const content = page.locator('#settingsContent');
  await expect(content.locator('[data-metric="cost"] b')).toHaveText('—');
  await expect(content.locator('[data-metric="tasks"] b')).toHaveText('1');
  await expect(content.locator('.st-usage .st-hint-text')).toHaveText('Codex meldet keine Kosten, diese Aufgaben sind nur gezählt.');
  await expect(content.locator('.st-chart')).toHaveCount(0); // no costs, no chart of zeros
  await expect(content.getByText('Textmenge')).toHaveCount(0);
  await expect(content.locator('[data-setting="usageMetric"]')).toHaveCount(0);
  body = { runs: [run('claude', 0.5), run('codex', null)], providers: [] };
  await chooseOption(page, '#setting-usageRange', 'month');
  await expect(content.locator('[data-metric="cost"] b')).toHaveText('0,50 $');
  // The amounts are the programs' own estimate (also for a subscription login): never shown as a bill.
  await expect(content.locator('[data-metric="cost"] small')).toHaveText('Geschätzte Kosten');
  await expect(content.locator('[data-metric="tasks"] b')).toHaveText('2');
  await expect(content.locator('.st-chart')).toHaveCount(1);
  // Claude Code reports costs: one of its tasks without a cost (stopped early) is counted, Claude Code is not named.
  body = { runs: [run('claude', 0.5), run('claude', null), run('claude', null)], providers: [] };
  await chooseOption(page, '#setting-usageRange', 'week');
  await expect(content.locator('[data-metric="tasks"] b')).toHaveText('3');
  await expect(content.locator('.st-usage .st-hint-text')).toHaveText('Geschätzte Beträge in US-Dollar, so wie die Programme sie melden. Mit einem Abo sind das nur Richtwerte, bezahlt wird das Abo. 2 Aufgaben ohne Kostenangabe sind nur gezählt.');
  // A quiet summary of a long chat costs, but nobody hears of it as a task.
  body = { runs: [run('claude', 0.5), { ...run('claude', 0.25), status: 'compact' }, { ...run('claude', null), status: 'compact' }], providers: [] };
  await chooseOption(page, '#setting-usageRange', 'month');
  await expect(content.locator('[data-metric="cost"] b')).toHaveText('0,75 $');
  await expect(content.locator('[data-metric="tasks"] b')).toHaveText('1');
  await expect(content.locator('.st-usage .st-hint-text')).not.toContainText('ohne Kostenangabe');
  body = { runs: [run('claude', 0.5)], providers: [] };
  await chooseOption(page, '#setting-usageRange', 'week');
  // Both kinds at once: one sentence, "nur gezählt" once.
  body = { runs: [run('claude', 0.5), run('claude', null), run('codex', null)], providers: [] };
  await chooseOption(page, '#setting-usageRange', 'month');
  await expect(content.locator('[data-metric="tasks"] b')).toHaveText('3');
  await expect(content.locator('.st-usage .st-hint-text')).toHaveText('Geschätzte Beträge in US-Dollar, so wie die Programme sie melden. Mit einem Abo sind das nur Richtwerte, bezahlt wird das Abo. Codex meldet keine Kosten, diese Aufgaben sind nur gezählt, ebenso eine weitere ohne Kostenangabe.');
});

test('profile: a page that is drawn anew while a name is typed keeps the text, the focus and saves it when the field is left', async ({ page, request }) => {
  const before = (await (await request.get('/api/settings')).json()).name;
  await request.put('/api/settings', { data: { name: 'E2E Name' } });
  await start(page);
  await settings(page, 'profile');
  const name = page.locator('[data-input-setting="name"]');
  await page.waitForLoadState('networkidle');
  const old = await name.elementHandle();
  await name.fill('E2E Neu');
  await settings(page, 'profile'); // the open page once more: it is drawn anew
  await expect.poll(() => old.evaluate(node => node.isConnected)).toBe(false);
  await expect(name).toHaveValue('E2E Neu');
  expect((await (await request.get('/api/settings')).json()).name).toBe('E2E Name'); // only leaving saves
  await name.press('Enter');
  await expect.poll(async () => (await (await request.get('/api/settings')).json()).name).toBe('E2E Neu');
  await request.put('/api/settings', { data: { name: before || 'Ich' } });
});

test('profile: a name the server did not take stays in the field, and leaving the page says so', async ({ page, request }) => {
  const before = (await (await request.get('/api/settings')).json()).name;
  await request.put('/api/settings', { data: { name: 'E2E Name' } });
  await page.route('**/api/settings', route => (route.request().method() === 'PUT' ? route.fulfill({ status: 500, json: { error: 'kaputt' } }) : route.continue()));
  await start(page);
  await settings(page, 'profile');
  const name = page.locator('[data-input-setting="name"]');
  await page.waitForLoadState('networkidle');
  await name.fill('E2E Neu');
  await name.press('Enter');
  await expect(window_(page)).toContainText('Das hat nicht geklappt');
  await expect(name).toHaveValue('E2E Neu');
  await name.fill('E2E Neu!');
  await window_(page).getByRole('button', { name: 'Allgemein', exact: true }).click();
  await expect(page.getByText('Dein Name wurde nicht gespeichert.')).toBeVisible();
  await page.unroute('**/api/settings');
  await settings(page, 'profile');
  await expect(name).toHaveValue('E2E Neu!');
  await name.press('Enter');
  await expect.poll(async () => (await (await request.get('/api/settings')).json()).name).toBe('E2E Neu!');
  await request.put('/api/settings', { data: { name: before || 'Ich' } });
});

test('profile: a field chosen while the page still loads keeps the focus', async ({ page }) => {
  let go;
  const held = new Promise(resolve => { go = resolve; });
  await page.route('**/api/instructions', async route => { await held; await route.continue(); });
  await start(page);
  await settings(page, 'profile');
  const name = page.locator('[data-input-setting="name"]');
  await name.click();
  const loaded = page.waitForResponse('**/api/instructions');
  go();
  await loaded;
  await expect(page.locator('[data-instructions]')).toBeEnabled();
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))); // the window sets its first focus a frame later
  await expect(name).toBeFocused();
});

test('profile: an emptied name says why it stays; a long name stays one line in the profile card', async ({ page, request }) => {
  const before = (await (await request.get('/api/settings')).json()).name;
  await request.put('/api/settings', { data: { name: 'E2E Name' } });
  await start(page);
  await settings(page, 'profile');
  const name = page.locator('[data-input-setting="name"]');
  await name.fill('');
  await name.press('Enter');
  await expect(page.getByText('Dein Name darf nicht leer sein. Der alte Name bleibt.')).toBeVisible();
  await expect(name).toHaveValue('E2E Name');
  const long = 'Langname '.repeat(11).trim().slice(0, 100);
  await name.fill(long);
  await name.press('Enter');
  await expect.poll(async () => (await (await request.get('/api/settings')).json()).name).toBe(long);
  await page.keyboard.press('Escape');
  await expect(window_(page)).not.toHaveClass(/\bopen\b/);
  await page.locator('#sbProfile').click();
  await page.locator('#sbProfileMenu [data-key="profile"]').click();
  const label = page.locator('.st-profile-intro b');
  await expect(label).toBeVisible();
  const box = await label.evaluate(el => ({ height: el.getBoundingClientRect().height, line: Number.parseFloat(getComputedStyle(el).lineHeight) || 20 }));
  expect(box.height).toBeLessThan(box.line * 1.5);
  await page.keyboard.press('Escape');
  await request.put('/api/settings', { data: { name: before || 'Ich' } });
});
