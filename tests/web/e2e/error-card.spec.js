import { expect, test } from '@playwright/test';

// An error message (card {kind:"error", fix}) is a plain note plus one button that leads to the place that fixes it; the chat's messages are mocked.
const FIXES = { login: 'Anmelden', model: 'Modell wählen', computer: 'Computer prüfen', retry: 'Nochmal versuchen' };

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  if (!bots.length) await request.post('/api/bots', { data: { name: 'Orbi' } });
});

async function open(page, fixes) {
  const [bot] = await (await page.request.get('/api/bots')).json();
  const now = Date.now();
  const messages = [
    { id: 1, botId: bot.id, role: 'user', text: 'Mach das bitte.', at: now - 120000, status: 'done' },
    ...fixes.map((fix, index) => ({ id: 2 + index, botId: bot.id, role: 'bot', text: `Das hat nicht geklappt (${fix}).`, at: now - 60000 + index, status: 'done', card: { kind: 'error', fix } })),
  ];
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue());
  await page.goto('/');
  await expect(page.locator('[data-error-fix]')).toHaveCount(fixes.length);
  return bot;
}

test('every error fix shows one real button with its German label', async ({ page }) => {
  await open(page, Object.keys(FIXES));
  for (const [fix, label] of Object.entries(FIXES)) {
    const button = page.locator(`[data-error-fix="${fix}"]`);
    await expect(button).toHaveText(label);
    expect(await button.evaluate(element => element.tagName)).toBe('BUTTON');
  }
  await expect(page.locator('.chat-card.hint', { hasText: 'Das hat nicht geklappt (login)' })).toBeVisible();
});

test('login and computer open the matching settings page, model opens the model picker, retry asks the server to run the order again', async ({ page }) => {
  const bot = await open(page, Object.keys(FIXES));
  await page.locator('[data-error-fix="login"]').click();
  await expect(page.locator('.st-nav [data-page="programs"]')).toHaveAttribute('aria-current', 'page');
  await page.keyboard.press('Escape');
  await page.locator('[data-error-fix="computer"]').click();
  await expect(page.locator('.st-nav [data-page="workspace"]')).toHaveAttribute('aria-current', 'page');
  await page.keyboard.press('Escape');
  await page.locator('[data-error-fix="model"]').click();
  await expect(page.locator('#chatModel')).toHaveAttribute('aria-expanded', 'true');
  await page.keyboard.press('Escape');
  // The route is the server's (POST …/retry); it is mocked here.
  let sent;
  await page.route(`**/api/bots/${bot.id}/retry`, route => { sent = route.request().postDataJSON(); return route.fulfill({ json: { ok: true } }); });
  await page.locator('[data-error-fix="retry"]').click();
  await expect.poll(() => sent).toEqual({ messageId: 5 });
  await expect(page.locator('#toast')).toHaveCount(0);
});

test('a retry the server refuses (409) says why, and a double click sends one request', async ({ page }) => {
  const bot = await open(page, ['retry']);
  let calls = 0, release;
  const gate = new Promise(resolve => { release = resolve; });
  await page.route(`**/api/bots/${bot.id}/retry`, async route => { calls += 1; await gate; return route.fulfill({ status: 409, json: { error: 'not the newest failed work', code: 'retry_refused' } }); });
  const button = page.locator('[data-error-fix="retry"]');
  await button.dblclick();
  await expect(button).toBeDisabled();
  release();
  await expect(page.locator('#toast')).toContainText('Nicht wiederholt');
  await expect(button).toBeEnabled();
  expect(calls).toBe(1);
});

for (const scheme of ['light', 'dark']) {
  test(`screenshot of an error message, ${scheme}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await open(page, ['login']);
    await page.screenshot({ path: test.info().outputPath('error-card.png') });
  });
}
