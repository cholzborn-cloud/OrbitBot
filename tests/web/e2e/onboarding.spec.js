import { fileURLToPath } from 'node:url';
import { test, expect } from '@playwright/test';
import { shot } from './helpers/shots.js';

test.use({ locale: 'de-DE', viewport: { width: 900, height: 640 }, reducedMotion: 'reduce' });

// Serve the actual assets in isolation. No changes to the shared test server or macOS permissions.
async function fixture(page, { mac = false, complete = false } = {}) {
  const base = 'http://localhost:7432';
  const settings = { language: 'de', theme: 'light', setupDone: complete, name: 'Alex', occupation: 'Autor', avatarFont: 'mono', notifications: { enabled: false, direct: false } };
  const bots = complete ? [{ id: 'main', name: 'Mira', primary: true, version: 1, job: 'Planung', figure: 'nova', color: '#e87031', harness: 'codex' }] : [];
  const writes = [];
  await page.route(`${base}/**`, async route => {
    const path = new URL(route.request().url()).pathname;
    if (!path.startsWith('/api/')) {
      const file = path.startsWith('/mac/') ? `apps/macos/ui/${path.slice(5)}` : `crates/server/assets/${path === '/' ? 'index.html' : path.slice(8)}`;
      return route.fulfill({ path: fileURLToPath(new URL(`../../../${file}`, import.meta.url)) });
    }
    const method = route.request().method();
    const data = route.request().postDataJSON();
    if (method !== 'GET' && !path.endsWith('/read')) writes.push({ path, method, data });
    if (path === '/api/events') return route.fulfill({ contentType: 'text/event-stream', body: 'retry: 60000\n\n' });
    if (path === '/api/settings') {
      if (method === 'PUT') Object.assign(settings, data);
      return route.fulfill({ json: settings });
    }
    if (path === '/api/state') return route.fulfill({ json: { bots, me: { name: settings.name }, harnesses: ['codex'], defaultHarness: 'codex' } });
    if (path === '/api/bots' && method === 'POST') {
      bots.push({ ...data, id: 'main', version: 1 });
      return route.fulfill({ json: bots[0], status: 201 });
    }
    if (path === '/api/bots/main' && method === 'PATCH') return route.fulfill({ json: Object.assign(bots[0], data) });
    const replies = {
      '/api/bots': bots, '/api/setup': { state: 'done' }, '/api/harnesses/auth': { harnesses: [] },
      '/api/setup/composio': { configured: true }, '/api/plugins/suggestions': { plugins: [{ slug: 'gmail', name: 'Gmail' }] },
      '/api/harnesses/codex/login': { id: 'example' }, '/api/logins/example': { status: 'running', code: 'ABCD' },
    };
    return route.fulfill({ json: replies[path] || [] });
  });
  if (mac) {
    await page.setViewportSize({ width: 1080, height: 700 });
    await page.addInitScript(() => {
      window.access = { screen: false, input: false, notifications: false };
      window.__TAURI__ = { core: { invoke: async command => {
        if (command === 'permission_status') return window.access;
        if (command === 'request_permission') return { granted: true };
        if (command === 'setup_server') throw new Error('Der Server antwortet nicht auf dem angegebenen Port');
        if (command === 'get_app_theme') return 'light';
        return {};
      } }, window: { getCurrentWindow: () => ({ show: async () => {} }) }, event: { listen: async () => () => {} } };
    });
  }
  return { base, bots, writes, settings };
}

async function searchSetup(page) {
  await page.locator('#openSearch').focus();
  await page.keyboard.press('ControlOrMeta+k');
  await page.locator('#globalSearchInput').fill('Ersteinrichtung');
  await page.locator('.search-hit', { hasText: 'Ersteinrichtung starten' }).click();
}

test('save failure stays editable and retry creates only one Orbi', async ({ page }) => {
  const { base, bots, writes } = await fixture(page);
  let fail = true;
  await page.route('**/api/settings', route => {
    if (route.request().method() === 'PUT' && fail) {
      fail = false;
      return route.fulfill({ status: 503, json: { error: 'Speichern fehlgeschlagen.' } });
    }
    return route.fallback();
  });
  await page.goto(base);
  const dialog = page.locator('.ob');
  await dialog.getByRole('button', { name: 'Los geht’s' }).click();
  await expect(dialog.locator('[name=person]')).toBeFocused();
  await dialog.locator('[name=person]').fill('Jana');
  await dialog.locator('[type=submit]').click();
  await dialog.locator('[name=orbiName]').fill('Nova');
  await expect(dialog.locator('[type=submit]')).toBeInViewport({ ratio: 1 });
  await dialog.locator('[type=submit]').click();
  await dialog.getByText('Später anmelden').click();
  await expect(dialog.locator('[data-slug=gmail]')).toBeVisible();
  await dialog.getByText('Einrichtung speichern', { exact: true }).click();
  await expect(dialog.locator('.ob-error')).not.toBeEmpty();
  await expect(dialog.locator('[data-to-chat]')).toHaveCount(0);
  await expect(dialog.locator('.ob-back')).toBeEnabled();
  await dialog.getByText('Erneut versuchen').click();
  await expect(dialog.locator('h1')).toContainText('Nova ist gespeichert');
  expect(bots).toHaveLength(1);
  expect(writes.filter(w => w.path === '/api/bots')).toHaveLength(1);
  expect(writes.find(w => w.path === '/api/settings').data).toEqual({ name: 'Jana', avatarColor: 'blau', setupDone: true }); // the blue shown as chosen
  await dialog.locator('[data-to-chat]').click();
  await expect(dialog).toHaveCount(0);
});

test('repeat from search traps focus, restores the opener and resumes without resetting settings', async ({ page }) => {
  const { base, writes, settings } = await fixture(page, { complete: true });
  await page.goto(base);
  await searchSetup(page);
  const dialog = page.locator('.ob');
  await expect(dialog.locator('[name=occupation]')).toHaveValue('Autor');
  // Setup leaves the window bar only its slot for the traffic lights; afterwards its buttons are back.
  await expect(page.locator('.window-bar')).toHaveCSS('width', '88px');
  await expect(page.locator('#openSearch')).toBeHidden();
  await dialog.locator('[type=submit]').focus();
  await page.keyboard.press('Tab');
  await expect(dialog.locator('.ob-cancel')).toBeFocused();
  await page.keyboard.press('Shift+Tab');
  await expect(dialog.locator('[type=submit]')).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(dialog.locator('[name=orbiName]')).toHaveValue('Mira');
  await dialog.locator('[name=orbiName]').fill('Juno');
  await page.keyboard.press('Escape'); // in a field Escape only leaves the field
  await expect(dialog).toBeVisible();
  await expect(dialog.locator('[name=orbiName]')).not.toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.locator('#openSearch')).toBeFocused();
  await expect(page.locator('#openSearch')).toBeVisible();
  settings.occupation = 'Redaktion';
  await page.reload();
  await searchSetup(page);
  await expect(dialog.locator('[name=orbiName]')).toHaveValue('Juno');
  await page.setViewportSize({ width: 390, height: 780 }); // the arrow and the words beside it stand on one line
  const middle = part => dialog.locator(part).evaluate(node => { const { top, bottom } = node.getBoundingClientRect(); return (top + bottom) / 2; });
  await expect.poll(() => page.evaluate(() => innerWidth)).toBe(390);
  expect(await middle('.ob-back')).toBeCloseTo(await middle('.ob-cancel'), 0);
  await dialog.locator('.ob-back').click();
  await expect(dialog.locator('[name=occupation]')).toHaveValue('Redaktion');
  await dialog.locator('[type=submit]').click();
  await dialog.locator('[type=submit]').click();
  await expect(dialog.locator('[data-to-chat]')).toBeVisible();
  expect(writes.filter(w => w.path === '/api/settings' || w.path.startsWith('/api/bots'))).toEqual([{ path: '/api/bots/main', method: 'PATCH', data: { name: 'Juno', version: 1 } }]);
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
});

test('a slow server setup shows its bar and says that it still loads', async ({ page }) => {
  test.slow(); // the faked clock runs minutes here, which takes WebKit about 15 s
  const { base } = await fixture(page);
  const text = 'Programme und Linux-Desktop für die Orbis laden';
  let setup = { state: 'running', step: 3, total: 4, share: 0.15, text, updatedAt: 1 };
  await page.route('**/api/setup', route => route.fulfill({ json: { ...setup } }));
  await page.clock.install();
  await page.goto(base);
  await page.locator('.ob-go button').click();
  await page.locator('.ob [type=submit]').click();
  await page.locator('.ob [type=submit]').click();
  const bar = page.locator('.ob-wait .loading-bar'), hint = page.locator('.ob-wait-hint');
  await page.clock.runFor(100);
  await expect(page.locator('.ob-wait-row')).toHaveText(`${text} …`);
  await expect(hint).toHaveText('Das dauert meist 15 Minuten, bei langsamem Internet bis zu einer Stunde.');
  await expect(bar).toHaveAttribute('aria-valuenow', '24'); // 10 % for the first two steps, 15 % of the rest
  expect((await bar.boundingBox()).width).toBeGreaterThan(200);
  // The server gives a sign of life, but the share stands still.
  for (let i = 0; i < 13; i++) { setup.updatedAt += 15; await page.clock.runFor(10_000); await page.waitForTimeout(20); }
  await expect(hint).toHaveText(/^Lädt noch, seit [12] Minuten? an derselben Stelle\. Bei langsamem Internet dauert es bis zu einer Stunde\.$/);
  await shot(page, 'setup-slow');
  // Without a sign of life the page does not claim that it goes on.
  for (let i = 0; i < 10; i++) { await page.clock.runFor(10_000); await page.waitForTimeout(20); }
  await expect(hint).toHaveText(/^Das dauert meist/);
  setup = { ...setup, text: 'Der Server hat gerade kein Internet. Sobald es da ist, geht es weiter' };
  await page.clock.runFor(4000);
  await expect(page.locator('.ob-wait-row')).toContainText('kein Internet');
  await expect(hint).toBeEmpty();
});

test('a failed server setup starts again from its button', async ({ page }) => {
  const { base, writes } = await fixture(page);
  let setup = { state: 'failed', step: 3, total: 4, text: 'Programme und Linux-Desktop für die Orbis laden', error: 'Der Speicher des Servers ist voll.' };
  await page.route('**/api/setup', route => route.fulfill({ json: setup }));
  await page.route('**/api/setup/retry', route => {
    writes.push({ path: '/api/setup/retry', method: route.request().method() });
    if (writes.filter(w => w.path === '/api/setup/retry').length === 1) return route.fulfill({ status: 409, json: { code: 'setup_retry_unavailable', error: 'Dieser Server kann die Einrichtung nicht selbst neu starten.' } });
    setup = { state: 'running', step: 3, total: 4, share: 0, text: 'Einrichtung startet' };
    return route.fulfill({ json: setup });
  });
  await page.goto(base);
  await page.locator('.ob-go button').click();
  await page.locator('.ob [type=submit]').click();
  await page.locator('.ob [type=submit]').click();
  const error = page.locator('.ob-error'), retry = page.getByRole('button', { name: 'Erneut versuchen' });
  await expect(error).toHaveText('Der Speicher des Servers ist voll.');
  await shot(page, 'setup-failed');
  // The server cannot: it says so and the button stays.
  await retry.click();
  await expect(error).toContainText('nicht selbst neu starten');
  await expect(retry).toBeEnabled();
  await retry.click();
  await expect(page.locator('.ob-wait-row')).toHaveText('Einrichtung startet …');
  await expect(error).toBeEmpty();
  await expect(retry).toBeHidden();
  setup = { state: 'ready' };
  await expect(page.locator('.ob-providers-step')).toBeVisible();
  expect(writes.filter(w => w.path === '/api/setup/retry')).toHaveLength(2);
});

test('manual permission check waits for a positive native status, and skipping stops pending requests', async ({ page }) => {
  const { base } = await fixture(page, { mac: true });
  await page.goto(base);
  await page.locator('.ob [type=submit]').click();
  const screen = page.locator('.ob-row', { hasText: 'Bildschirm sehen' });
  await screen.click();
  await screen.getByText('Prüfen').click();
  await expect(page.locator('.ob-error')).toContainText('noch nicht bestätigt');
  await expect(screen).not.toContainText('Erlaubt');
  await screen.click();
  await page.evaluate(() => { window.access.screen = true; });
  await screen.getByText('Prüfen').click();
  await expect(screen).toContainText('Erlaubt');
  await page.locator('.ob-row', { hasText: 'Apps steuern' }).click();
  await page.locator('.ob [data-next]').click();
  await expect(page.locator('[name=orbiName]')).toBeFocused();
});

test('Mac guide wraps Tab and returns focus, local errors use Mac wording', async ({ page }) => {
  const { base } = await fixture(page, { mac: true });
  await page.goto(`${base}/mac/index.html`);
  await page.locator('#start').click();
  await page.locator('#chooseNew').click();
  await page.locator('#provisionButton').click();
  await expect(page.locator('#host')).toHaveAttribute('aria-invalid', 'true');
  await page.locator('#guideOpen').click();
  const tab = page.locator('#providerChips [aria-selected=true]');
  await expect(tab).toBeFocused();
  await page.keyboard.press('Shift+Tab');
  await expect(page.locator('#guideClose')).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(tab).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(page.locator('#guideOpen')).toBeFocused();
  await page.locator('#back').click();
  await page.locator('#chooseLocal').click();
  await page.locator('#chooseVm').click();
  await expect(page.locator('#localStart')).toBeInViewport({ ratio: 1 });
  await page.locator('#localStart').click();
  await expect(page.locator('#offlineTitle')).toContainText('Mac');
  await expect(page.locator('#offlineReason')).not.toContainText('Server');
});

test('a plugin key is optional and stays clear of Skip at the minimum desktop size', async ({ page }) => {
  const { base, writes } = await fixture(page);
  await page.route('**/api/setup/composio', route => route.fulfill({ json: { configured: false } }));
  await page.goto(base);
  await page.locator('.ob-go button').click();
  await page.locator('.ob [type=submit]').click();
  await page.locator('.ob [type=submit]').click();
  await page.locator('.ob-providers-step .ob-buttons button').click();
  const key = page.locator('.ob-composio input');
  const skip = page.locator('.ob-plugins-step').getByRole('button', { name: 'Überspringen' });
  await expect(key).toBeInViewport({ ratio: 1 });
  await expect(skip).toBeInViewport({ ratio: 1 });
  const field = await key.boundingBox();
  expect(field.y + field.height).toBeLessThan((await skip.boundingBox()).y);
  await skip.click();
  await expect(page.locator('.ob-done')).toBeVisible();
  expect(writes.some(w => w.path === '/api/setup/composio')).toBe(false);
});

test('a pasted plugin key is checked at once and the button says so', async ({ page }) => {
  const { base } = await fixture(page);
  let release, sent = 0;
  const gate = new Promise(resolve => { release = resolve; });
  await page.route('**/api/setup/composio', async route => {
    if (route.request().method() !== 'PUT') return route.fulfill({ json: { configured: false } });
    sent++;
    await gate;
    return route.fulfill({ status: 400, json: { error: 'invalid' } });
  });
  await page.goto(base);
  await page.locator('.ob-go button').click();
  await page.locator('.ob [type=submit]').click();
  await page.locator('.ob [type=submit]').click();
  await page.locator('.ob-providers-step .ob-buttons button').click();
  await page.locator('.ob-composio input').evaluate(input => {
    input.value = 'ak_a_wrong_key';
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.dispatchEvent(new Event('paste', { bubbles: true }));
  });
  const button = page.locator('.ob-plugins-step .btn.primary');
  await expect(button).toHaveText('Wird geprüft …');
  await expect(button.locator('.loading-ring')).toBeVisible();
  await expect(button).toBeDisabled();
  release();
  await expect(button).toHaveText('Weiter');
  await expect(button).toBeEnabled();
  await expect(page.locator('#pvComposioError')).toBeVisible();
  expect(sent).toBe(1);
});

test('login exposes one copy label and reports a failed clipboard inline', async ({ page }) => {
  const { base } = await fixture(page);
  await page.goto(base);
  await page.evaluate(async () => {
    document.execCommand = () => false;
    Object.defineProperty(navigator, 'clipboard', { value: undefined });
    const login = await import('/assets/login.js');
    login.openLogin('codex');
  });
  const copy = page.locator('.lg-copy');
  await expect(copy).toHaveAccessibleName('Kopieren');
  await copy.click();
  await expect(page.locator('[data-copy-error]')).toContainText('Kopieren fehlgeschlagen');
  await page.evaluate(() => { document.execCommand = () => true; });
  await copy.click();
  await expect(copy).toHaveAccessibleName('Kopiert');
  await expect(page.locator('[data-copy-error]')).toBeHidden();
  await page.keyboard.press('Escape');
  await expect(page.locator('.ob')).toBeVisible();
});

test('a sign-in deferred during setup moves the first Orbi to the program signed in later', async ({ page }) => {
  const { base, bots, writes } = await fixture(page);
  // Codex is the default program but not signed in; Claude gets a key only after setup.
  const auth = { claude: { id: 'claude', state: 'login', canLogin: false }, codex: { id: 'codex', state: 'login', canLogin: true } };
  await page.route(`${base}/api/harnesses/auth`, route => route.fulfill({ json: { harnesses: Object.values(auth) } }));
  await page.route(`${base}/api/harnesses/claude/key`, route => {
    writes.push({ path: '/api/harnesses/claude/key', method: route.request().method() });
    auth.claude = { ...auth.claude, via: 'key', keySet: true };
    return route.fulfill({ json: { ok: true } });
  });
  await page.goto(base);
  const dialog = page.locator('.ob');
  await dialog.getByRole('button', { name: 'Los geht’s' }).click();
  await dialog.locator('[name=person]').fill('Jana');
  await dialog.locator('[type=submit]').click();
  await dialog.locator('[name=orbiName]').fill('Nova');
  await dialog.locator('[type=submit]').click();
  await dialog.getByText('Später anmelden').click();
  await dialog.getByText('Einrichtung speichern', { exact: true }).click();
  await expect(dialog.locator('h1')).toContainText('Nova ist gespeichert');
  expect(writes.find(w => w.path === '/api/bots').data.harness).toBeUndefined(); // the Orbi starts on the default program
  await dialog.locator('[data-sign-in]').click();
  const row = page.locator('[data-program-row="claude"]');
  await row.locator('.pv-toggle').click();
  await row.locator('[data-key-edit]').click();
  await row.locator('input[type="password"]').fill(`sk-ant-${'k'.repeat(30)}`);
  await row.getByRole('button', { name: 'Speichern' }).click();
  await expect(row.locator('.pv-note')).toContainText('Nova arbeitet jetzt mit Claude');
  const moved = writes.filter(w => w.path === '/api/bots/main' && w.method === 'PATCH' && w.data?.harness);
  expect(moved.map(w => w.data)).toEqual([{ harness: 'claude', version: 1 }]);
  expect(bots[0].harness).toBe('claude');
  await shot(page, 'programs-first-orbi-moved');
  // Done once: opening Programs again changes nothing more.
  await page.reload();
  await expect.poll(() => writes.filter(w => w.path === '/api/bots/main' && w.method === 'PATCH' && w.data?.harness).length).toBe(1);
});

test('the look chosen in setup stays when a sign-in saves the default program', async ({ page }) => {
  const { base, writes, settings } = await fixture(page);
  settings.theme = 'dark';
  const auth = { claude: { id: 'claude', state: 'login', canLogin: false }, codex: { id: 'codex', state: 'login', canLogin: true } };
  await page.route(`${base}/api/harnesses/auth`, route => route.fulfill({ json: { harnesses: Object.values(auth) } }));
  await page.route(`${base}/api/harnesses/claude/key`, route => {
    auth.claude = { ...auth.claude, via: 'key', keySet: true };
    return route.fulfill({ json: { ok: true } });
  });
  await page.goto(base);
  const dialog = page.locator('.ob'), html = page.locator('html');
  await dialog.getByRole('button', { name: 'Los geht’s' }).click();
  await dialog.locator('[name=person]').fill('Jana');
  await dialog.getByText('Hell', { exact: true }).click();
  await expect(html).toHaveAttribute('data-theme', 'light');
  await dialog.locator('[type=submit]').click();
  await dialog.locator('[name=orbiName]').fill('Nova');
  await dialog.locator('[type=submit]').click();
  const row = dialog.locator('[data-program-row="claude"]');
  await row.locator('.pv-toggle').click();
  await row.locator('[data-key-edit]').click();
  await row.locator('input[type="password"]').fill(`sk-ant-${'k'.repeat(30)}`);
  await row.getByRole('button', { name: 'Speichern' }).click();
  await expect.poll(() => writes.some(w => w.path === '/api/settings' && w.data?.defaultHarness === 'claude')).toBe(true);
  await expect(row.locator('.pv-note')).toBeVisible();
  await expect(html).toHaveAttribute('data-theme', 'light');
  await dialog.locator('.ob-cancel').click();
  await expect(html).toHaveAttribute('data-theme', 'dark');
});

test('"Später fortsetzen" in the first setup says that setup continues at the next start, and it does', async ({ page }) => {
  const { base } = await fixture(page);
  await page.goto(base);
  const dialog = page.locator('.ob');
  await dialog.getByRole('button', { name: 'Los geht’s' }).click();
  await expect(dialog.locator('.ob-cancel')).toHaveAttribute('title', /beim nächsten Öffnen weiter/);
  await dialog.locator('.ob-cancel').click();
  await expect(dialog).toHaveCount(0);
  await page.reload();
  await expect(page.locator('.ob')).toBeVisible();
});

test('420 wide: the welcome keeps a margin and every colour of the first Orbi is inside the window', async ({ page }) => {
  const { base } = await fixture(page);
  await page.setViewportSize({ width: 420, height: 800 });
  await page.goto(base);
  const dialog = page.locator('.ob');
  await expect(dialog.getByRole('button', { name: 'Los geht’s' })).toBeEnabled();
  for (const word of await dialog.locator('.ob-word').all()) {
    const box = await word.boundingBox();
    expect(box.x).toBeGreaterThanOrEqual(16);
    expect(box.x + box.width).toBeLessThanOrEqual(404);
  }
  await dialog.getByRole('button', { name: 'Los geht’s' }).click();
  await dialog.locator('[type=submit]').click();
  const dots = dialog.locator('.ob-colors .ob-dot');
  await expect(dots).toHaveCount(14);
  for (const dot of await dots.all()) await expect(dot).toBeInViewport({ ratio: 1 });
  await dots.first().click();
  await expect(dots.first()).toHaveAttribute('aria-checked', 'true');
});

for (const [width, height] of [[375, 667], [420, 800], [600, 700]]) test(`${width} wide: no figure of the welcome lies behind the words or the button`, async ({ page }) => {
  const { base } = await fixture(page);
  await page.setViewportSize({ width, height });
  await page.goto(base);
  const dialog = page.locator('.ob');
  await expect(dialog.getByRole('button', { name: 'Los geht’s' })).toBeEnabled();
  await page.waitForTimeout(300);
  const hits = await page.evaluate(() => {
    const boxes = selector => [...document.querySelectorAll(selector)].map(el => el.getBoundingClientRect());
    const solid = [...boxes('.ob-word'), ...boxes('.ob-go button'), ...boxes('.ob-cancel')], figures = boxes('.ob-orb');
    return { figures: figures.length, seen: figures.filter(f => f.top >= 0 && f.bottom <= innerHeight).length, over: figures.filter(f => solid.some(s => f.left < s.right && s.left < f.right && f.top < s.bottom && s.top < f.bottom)).length };
  });
  expect(hits).toEqual({ figures: 15, seen: 15, over: 0 });
});

// "Später fortsetzen" and then another language in the settings: the setup is still open, and the next page kept taking the system's.
for (const [locale, language, start] of [['de-DE', 'en', /Let’s go/], ['en-US', 'de', /Los geht’s/]]) test(`a chosen language stays while the setup is open (${locale} → ${language})`, async ({ browser }) => {
  const context = await browser.newContext({ locale, reducedMotion: 'reduce' }), page = await context.newPage();
  const { base, writes, settings } = await fixture(page);
  settings.language = language;
  await page.goto(base);
  await expect(page.locator('html')).toHaveAttribute('lang', language);
  await page.waitForTimeout(800);
  await expect(page.locator('html')).toHaveAttribute('lang', language);
  await expect(page.locator('.ob-go button')).toHaveText(start);
  expect(writes.filter(write => write.path === '/api/settings' && write.data?.language)).toEqual([]);
  await context.close();
});

test('a new server without a language takes the one of the browser once', async ({ browser }) => {
  for (const [locale, language] of [['de-DE', 'de'], ['en-US', 'en']]) {
    const context = await browser.newContext({ locale, reducedMotion: 'reduce' }), page = await context.newPage();
    const { base, writes, settings } = await fixture(page);
    settings.language = null;
    await page.goto(base);
    await expect.poll(() => settings.language).toBe(language);
    await expect(page.locator('html')).toHaveAttribute('lang', language);
    expect(writes.filter(write => write.data?.language)).toHaveLength(1);
    await context.close();
  }
});

test('"Alle erlauben" goes on to screen and control after a no to notifications', async ({ page }) => {
  const { base } = await fixture(page, { mac: true });
  await page.addInitScript(() => {
    window.asked = []; window.opened = [];
    const invoke = window.__TAURI__.core.invoke;
    window.__TAURI__.core.invoke = async (command, args) => {
      if (command === 'request_permission') { window.asked.push(args.kind); if (args.kind !== 'notifications') window.access[args.kind] = true; }
      if (command === 'open_permission_settings') window.opened.push(args.kind);
      if (command === 'set_open_at_login') { window.asked.push('login'); return { enabled: true }; }
      return invoke(command, args);
    };
  });
  await page.goto(base);
  await page.locator('.ob [type=submit]').click();
  await page.locator('.ob [data-all]').click();
  await expect(page.locator('.ob-row', { hasText: 'Apps steuern' })).toContainText('Erlaubt');
  expect(await page.evaluate(() => window.asked)).toEqual(['notifications', 'login', 'screen', 'input']);
  expect(await page.evaluate(() => window.opened)).toEqual([]);
  await expect(page.locator('.ob-error')).toContainText('Benachrichtigungen sind noch nicht erlaubt');
  // The row alone still leads to the settings: macOS asks only once.
  await page.locator('.ob-row', { hasText: 'Benachrichtigungen' }).click();
  await expect.poll(() => page.evaluate(() => window.opened)).toEqual(['notifications']);
});

test('setup keeps the picked look over a reload and over settings that arrive meanwhile, and "Continue later" drops it', async ({ page }) => {
  const { base, settings } = await fixture(page);
  settings.theme = 'dark';
  await page.goto(base);
  const dialog = page.locator('.ob'), html = page.locator('html');
  await dialog.getByRole('button', { name: 'Los geht’s' }).click();
  await expect(html).toHaveAttribute('data-theme', 'dark');
  await dialog.getByRole('tab', { name: 'Hell' }).click();
  await expect(html).toHaveAttribute('data-theme', 'light');
  await page.reload();
  await expect(dialog.getByRole('tab', { name: 'Hell' })).toHaveAttribute('aria-selected', 'true');
  await page.evaluate(async () => { const { applyAppSettings, store } = await import('/assets/core/app.js'); applyAppSettings({ ...store.get().appSettings }); });
  await expect(html).toHaveAttribute('data-theme', 'light');
  await dialog.locator('.ob-cancel').click();
  await expect(html).toHaveAttribute('data-theme', 'dark');
});

test('320 px wide: the back arrow, the progress dots and "Später fortsetzen" stand side by side', async ({ page }) => {
  const { base } = await fixture(page);
  await page.setViewportSize({ width: 320, height: 568 });
  await page.goto(base);
  const dialog = page.locator('.ob');
  await dialog.getByRole('button', { name: 'Los geht’s' }).click();
  const [back, dots, cancel] = await Promise.all(['.ob-back', '.ob-dots', '.ob-cancel'].map(part => dialog.locator(part).boundingBox()));
  expect(back.x).toBeGreaterThanOrEqual(0);
  expect(dots.x).toBeGreaterThanOrEqual(back.x + back.width);
  expect(cancel.x).toBeGreaterThanOrEqual(dots.x + dots.width);
  expect(cancel.x + cancel.width).toBeLessThanOrEqual(320);
});
