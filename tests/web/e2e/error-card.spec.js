import { expect, test } from '@playwright/test';

// An error message (card {kind:"error", fix}) is a plain note plus one button that leads to the place that fixes it; the chat's messages are mocked.
const FIXES = { login: 'Anmelden', model: 'Modell wählen', retry: 'Nochmal versuchen' };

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

test('login opens the matching settings page, model opens the model picker, retry asks the server to run the order again', async ({ page }) => {
  const bot = await open(page, Object.keys(FIXES));
  await page.locator('[data-error-fix="login"]').click();
  await expect(page.locator('.st-nav [data-page="programs"]')).toHaveAttribute('aria-current', 'page');
  await page.keyboard.press('Escape');
  await page.locator('[data-error-fix="model"]').click();
  await expect(page.locator('#chatModel')).toHaveAttribute('aria-expanded', 'true');
  await page.keyboard.press('Escape');
  // The route is the server's (POST …/retry); it is mocked here.
  let sent;
  await page.route(`**/api/bots/${bot.id}/retry`, route => { sent = route.request().postDataJSON(); return route.fulfill({ json: { ok: true } }); });
  await page.locator('[data-error-fix="retry"]').click();
  await expect.poll(() => sent).toEqual({ messageId: 4 });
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

test('a card that was already tried again keeps its line and loses the button', async ({ page }) => {
  const [bot] = await (await page.request.get('/api/bots')).json();
  const messages = [{ id: 2, botId: bot.id, role: 'bot', text: 'Das hat nicht geklappt.', at: Date.now() - 60000, status: 'done', error: true, card: { kind: 'error', fix: 'retry', retried: true } }];
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue());
  await page.goto('/');
  await expect(page.locator('.chat-card.hint', { hasText: 'Das hat nicht geklappt.' })).toBeVisible();
  await expect(page.locator('[data-error-fix]')).toHaveCount(0);
  await page.screenshot({ path: test.info().outputPath('retried.png') });
});

test.describe('English app', () => {
  const SIGNED_OUT = 'I am signed out right now. Sign me in again briefly under Settings → Programs.';
  test.beforeEach(async ({ request }) => { await request.put('/api/settings', { data: { language: 'en' } }); });
  test.afterEach(async ({ page, request }) => {
    await page.goto('about:blank');
    await request.put('/api/settings', { data: { language: 'de' } });
  });
  /** The chat of an Orbi on Claude Code; `rows` are [role, text, card]. */
  async function chat(page, rows) {
    const bots = await (await page.request.get('/api/bots')).json();
    const bot = bots.find(item => item.harness === 'claude') || await (await page.request.post('/api/bots', { data: { name: 'Signy', harness: 'claude' } })).json();
    const messages = rows.map(([role, text, card, error = true], index) => ({ id: 1 + index, botId: bot.id, role, text, at: Date.now() - 60000 + index, status: 'done', ...(card ? { card, error } : {}) }));
    await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue());
    await page.route('**/api/harnesses/claude/login', route => route.fulfill({ json: { id: 'fake1' } }));
    await page.route('**/api/logins/fake1', route => route.fulfill({ json: { id: 'fake1', status: 'running', url: 'https://example.com/login' } }));
    await page.goto(`/#bot=${bot.id}`);
    await expect(page.locator('html')).toHaveAttribute('lang', 'en', { timeout: 15000 });
  }

  test('three failed messages show one sign-in card with Close and Sign in now', async ({ page }) => {
    const login = { kind: 'error', fix: 'login' };
    await chat(page, [1, 2, 3].flatMap(n => [['user', `Please find a table for ${n}`], ['bot', SIGNED_OUT, login]]));
    const card = page.locator('.chat-card.hint');
    await expect(card).toHaveCount(1);
    await expect(card).toContainText('Claude Code is not signed in');
    await page.screenshot({ path: test.info().outputPath('sign-in-en.png') });
    await expect(card.getByRole('button', { name: 'Sign in now' })).toBeVisible();
    await card.getByRole('button', { name: 'Close' }).click();
    await expect(card).toHaveCount(0);
  });

  test('after a message in German a card still opens the sign-in and the settings in the language of the app', async ({ page }) => {
    const login = { kind: 'error', fix: 'login' };
    await chat(page, [['user', 'Such mir bitte einen Tisch'], ['bot', 'Kaputt.', login, false], ['bot', SIGNED_OUT, login]]);
    await page.getByRole('button', { name: 'Sign in now' }).click();
    const dialog = page.getByRole('dialog', { name: 'Sign in to Claude Code' });
    await expect(dialog).toBeVisible();
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await expect(dialog).toHaveCount(0);
    await page.locator('[data-error-fix="login"]').click();
    await expect(page.locator('#settingsWindow.open')).toContainText('Back to chat');
    await expect(page.locator('#settingsWindow')).not.toContainText(/Zurück zum Chat|Profil\b|Programme|Melde dich/);
    await page.screenshot({ path: test.info().outputPath('settings-en.png') });
  });
});

for (const scheme of ['light', 'dark']) {
  test(`screenshot of an error message, ${scheme}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await open(page, ['login']);
    await page.screenshot({ path: test.info().outputPath('error-card.png') });
  });
}

// The server runs again only the newest failed work, and only while the Orbi has nothing to do (retry_failed): the button shows only then.
test('an older error card loses "Nochmal versuchen", sign-in and model stay, and a working or waiting Orbi offers none', async ({ page }) => {
  const [bot] = await (await page.request.get('/api/bots')).json();
  const now = Date.now();
  const line = (id, fix) => ({ id, botId: bot.id, role: 'bot', text: `Das hat nicht geklappt (${id}).`, at: now - 60000 + id, status: 'done', error: true, card: { kind: 'error', fix } });
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: [line(2, 'retry'), line(3, 'model'), line(4, 'retry')] }) : route.continue());
  let state = {};
  // The app reads its Orbis from the server state.
  await page.route('**/api/state', async route => {
    const answer = await route.fetch(), body = await answer.json();
    return route.fulfill({ response: answer, json: { ...body, bots: body.bots.map(one => one.id === bot.id ? { ...one, ...state } : one) } });
  });
  const retry = page.locator('[data-error-fix="retry"]');
  await page.goto('/');
  await expect(page.locator('[data-error-fix="model"]')).toBeVisible();
  await expect(retry).toHaveCount(1);
  await expect(page.locator('[data-message-id="4"] [data-error-fix="retry"]')).toBeVisible();
  await page.screenshot({ path: test.info().outputPath('only-newest.png') });
  for (const busy of [{ working: true }, { waiting: true }]) {
    state = busy;
    await page.reload();
    await expect(page.locator('[data-error-fix="model"]')).toBeVisible();
    await expect(retry).toHaveCount(0);
  }
});
