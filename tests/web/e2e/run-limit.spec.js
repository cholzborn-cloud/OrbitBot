import { expect, test } from '@playwright/test';

/** Settings > General: how many Orbis work at once, with the recommendation and the warning above it. */
const runs = async page => (await page.request.get('/api/run-limit')).json();

// The choice is stored on the shared server: the other specs run with the server's own number.
test.afterEach(async ({ page }) => { await page.request.put('/api/settings', { data: { maxConcurrentRuns: null } }); });

async function open(page) {
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'general' }, cancelable: true })));
  return page.locator('[data-anchor="runs"]');
}

test('Orbis at once: stepped, typed past the warning, kept over a reload, back to the recommendation and reset', async ({ page }) => {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.request.put('/api/settings', { data: { setupDone: true, name: 'Test', language: 'de', maxConcurrentRuns: null } });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const info = await runs(page);
  let section = await open(page);
  const input = section.locator('#settingsRunLimit');
  await expect(input).toHaveValue(String(info.serverDefault));

  await section.getByRole('button', { name: /^Erhöhen/ }).click();
  await expect.poll(async () => (await runs(page)).chosen).toBe(info.serverDefault + 1);

  // The keyboard, past twice the recommendation: a warning, and saved all the same.
  const high = info.recommended * 2 + 1;
  await input.fill(String(high));
  await input.press('Enter');
  await expect(section.getByRole('status')).toContainText('Das ist viel für den Computer deiner Orbis');
  await expect.poll(async () => (await runs(page)).limit).toBe(high);

  await page.reload();
  await expect(page.locator('#connection')).toHaveText(/Live/);
  section = await open(page);
  await expect(section.locator('#settingsRunLimit')).toHaveValue(String(high));

  await section.getByRole('button', { name: `Empfohlen: ${info.recommended}` }).click();
  await expect(section.getByRole('status')).toBeEmpty();
  await expect(section).toContainText('Das ist die empfohlene Zahl');
  await expect.poll(async () => (await runs(page)).chosen).toBe(info.recommended);

  await page.locator('[data-action="reset-settings"]').click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Zurücksetzen' }).click();
  await expect.poll(async () => (await runs(page)).chosen).toBe(null);
  await expect(section.locator('#settingsRunLimit')).toHaveValue(String(info.serverDefault));
  expect(errors).toEqual([]);
});

test('Orbis at once: the section holds its place while it loads and offers to try again after a failure', async ({ page }) => {
  await page.request.put('/api/settings', { data: { setupDone: true, name: 'Test', language: 'de' } });
  let answer;
  const asked = new Promise(resolve => { answer = resolve; });
  await page.route('**/api/run-limit', async route => { await asked; await route.fulfill({ status: 500, contentType: 'application/json', body: '{"error":"x"}' }); });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const section = await open(page);
  await expect(section).toContainText('wird gerade geprüft');
  const below = page.locator('[data-anchor="notifications"]');
  // null while the page draws itself again: ask until there is a box
  let before;
  await expect.poll(async () => (before = (await below.boundingBox())?.y ?? 0)).toBeGreaterThan(0);
  answer();
  await expect(section.getByRole('button', { name: 'Erneut versuchen' })).toBeVisible();
  await page.unroute('**/api/run-limit');
  await section.getByRole('button', { name: 'Erneut versuchen' }).click();
  await expect(section.locator('#settingsRunLimit')).toBeAttached();
  // Loaded, the section is as high as while it loaded: nothing below has moved.
  await expect.poll(async () => Math.abs(((await below.boundingBox())?.y ?? Infinity) - before)).toBeLessThanOrEqual(2);
});
