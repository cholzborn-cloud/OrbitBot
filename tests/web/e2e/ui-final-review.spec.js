import { expect, test } from '@playwright/test';
import { chooseOption } from './helpers.js';

// Findings of the final review of 0.5.9: the approval level while it saves, failures of a closed dialog or page,
// the ring of a busy button with reduced motion, and the focus over a repaint.

const json = (body, status = 200) => ({ status, contentType: 'application/json', body: JSON.stringify(body) });
const gate = () => { let open; const wait = new Promise(resolve => { open = resolve; }); return { wait, open }; };
const openSettings = (page, name) => page.evaluate(detail => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: detail }, cancelable: true })), name);
const made = [];

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, name: 'Test', approvalMode: 'auto' } });
  for (const name of ['Endprobe A', 'Endprobe B']) made.push((await (await request.post('/api/bots', { data: { name, harness: 'claude' } })).json()).id);
});
test.afterAll(async ({ request }) => {
  for (const id of made) await request.delete(`/api/bots/${id}`);
  for (const rule of await (await request.get('/api/approval-rules')).json()) await request.delete(`/api/approval-rules/${rule.id}`);
});

async function start(page) {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  return errors;
}

/** Holds back the save of the level; `release` answers it, `status` 500 refuses it. */
async function holdMode(page, status) {
  const held = gate();
  await page.route(url => url.pathname === '/api/settings', async route => {
    const request = route.request();
    if (request.method() !== 'PUT' || !request.postDataJSON().approvalMode) return route.continue();
    await held.wait;
    if (status === 500) return route.fulfill(json({ error: 'boom' }, 500));
    const saved = await (await route.fetch({ method: 'GET', postData: undefined })).json();
    return route.fulfill(json({ ...saved, approvalMode: request.postDataJSON().approvalMode }));
  });
  return held.open;
}

test('the chosen standard stays when the page repaints while it saves', async ({ page }) => {
  const rules = gate();
  await page.route(url => url.pathname === '/api/approval-rules', async route => { await rules.wait; await route.continue(); });
  const release = await holdMode(page);
  await start(page);
  await openSettings(page, 'security');
  await chooseOption(page, '#setting-approvalMode', 'all');
  rules.open(); // the late load repaints the page
  await expect(page.locator('#sec-rules')).toBeVisible();
  await expect.poll(() => page.locator('#setting-approvalMode').evaluate(el => el.value)).toBe('all');
  const saved = page.waitForResponse(response => response.request().method() === 'PUT');
  release();
  await saved;
});

test('a standard that cannot be saved says so on another page too', async ({ page }) => {
  const release = await holdMode(page, 500);
  await start(page);
  await openSettings(page, 'security');
  await chooseOption(page, '#setting-approvalMode', 'all');
  await openSettings(page, 'general');
  release();
  await expect(page.locator('#toast')).toBeVisible();
});

test('a group saved with the dialog closed meanwhile says why it failed', async ({ page }) => {
  const held = gate();
  await page.route(url => url.pathname === '/api/groups', async route => {
    if (route.request().method() !== 'POST') return route.continue();
    await held.wait;
    return route.fulfill(json({ error: 'boom' }, 500));
  });
  const errors = await start(page);
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-group-editor', { detail: {} })));
  await page.locator('#orbisGroupName').fill('Endprobe Gruppe');
  for (const name of ['Endprobe A', 'Endprobe B']) await page.locator('#orbisGroupMembers').getByText(name, { exact: true }).click();
  await page.locator('#orbisGroupSave').click();
  await page.keyboard.press('Escape');
  await expect(page.locator('#orbisGroupEditor')).toHaveCount(0);
  held.open();
  await expect(page.locator('#toast')).toBeVisible();
  expect(errors).toEqual([]);
});

test('the ring of a busy button keeps turning, slowly, with reduced motion', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await start(page);
  const ring = await page.evaluate(() => {
    const button = Object.assign(document.createElement('button'), { className: 'btn primary busy', textContent: 'x' });
    document.body.append(button);
    const style = getComputedStyle(button, '::after');
    return [style.animationName, style.animationDuration, style.animationIterationCount];
  });
  expect(ring).toEqual(['btn-busy', '2.4s', 'infinite']);
});

test('the focus stays on an exception when the page repaints', async ({ page }) => {
  await start(page);
  await openSettings(page, 'security');
  await page.locator('#sec-apps').click();
  await page.locator('#settingsRuleContains').fill('Gmail');
  await page.locator('#settingsRule button[type="submit"]').click();
  await expect(page.getByRole('button', { name: 'Gmail entfernen' })).toBeVisible(); // saved and drawn
  await page.locator('#sec-rules').click();
  const chip = page.locator('input[data-toggle="except.loeschen"]');
  await chip.focus();
  // A rule that came while the stream was down: only a changed list is drawn again.
  await page.evaluate(() => { document.activeElement.dataset.old = '1'; });
  const rule = await (await page.request.post('/api/approval-rules', { data: { reason: 'dauerhaft', mode: 'ask', contains: 'Endprobe App' } })).json();
  await page.evaluate(() => window.dispatchEvent(new Event('orbit:resync')));
  await expect(page.locator('[data-old]')).toHaveCount(0); // repainted
  await expect(chip).toBeFocused();
  await page.request.delete(`/api/approval-rules/${rule.id}`);
});

test('a wrong field of a vault entry is announced', async ({ page }) => {
  await start(page);
  await openSettings(page, 'vault');
  await page.locator('[data-action="open-vault"]').click();
  await chooseOption(page, '#vaultKind', 'address');
  await page.locator('#vaultSave').click();
  await expect(page.locator('#vault [aria-invalid="true"]').first()).toBeAttached();
});
