import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';

// Einstellungen → Programme and → Plugins (ADR 15): programs with one main action, Abmelden, own key, Composio in
// steps, own MCP servers, and the chat card that signs a program in. The server runs with fake
// programs (tests/web/fixtures/bin): no sign-in ever finishes and nothing real is touched.
test.describe.configure({ mode: 'serial' });

const signCodexIn = () => {
  mkdirSync(join(process.env.E2E_HOME, '.codex'), { recursive: true });
  writeFileSync(join(process.env.E2E_HOME, '.codex', 'auth.json'), '{}');
};
const openProviders = (page, anchor = null) => page.evaluate(to => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: to && to !== 'programs' ? 'providers' : 'programs', anchor: to }, cancelable: true })), anchor);
async function expand(row) {
  const toggle = row.locator('[aria-expanded]');
  await expect(toggle).toBeVisible();
  if (await toggle.getAttribute('aria-expanded') === 'false') await toggle.click();
}
async function editKey(row) {
  await expand(row);
  await row.locator('[data-key-edit]').click();
}
async function startClaude(page) {
  const row = page.locator('[data-program-row="claude"]');
  await expand(row);
  await row.getByRole('button', { name: /^Konto/ }).click();
}

test.beforeEach(async ({ request, page, context }) => {
  signCodexIn();
  await request.put('/api/settings', { data: { setupDone: true, name: 'Test' } });
  context.on('page', popup => popup.close().catch(() => {})); // sign-in pages open in a new tab: close them
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
});

// Only the program list's own path, with or without ?known=1 (a glob such as **/api/harnesses/auth misses the query).
const AUTH = url => url.pathname === '/api/harnesses/auth';
const KNOWN = url => AUTH(url) && url.searchParams.get('known') === '1';
const LIVE = url => AUTH(url) && !url.searchParams.has('known');

test('programs: the last checked state shows at once while the live check still runs, then the live one replaces it', async ({ page }) => {
  await page.route(KNOWN, route => route.fulfill({ json: { cached: true, checkedAt: 1, harnesses: [{ id: 'codex', state: 'login', canLogin: true }] } }));
  let release;
  const held = new Promise(resolve => { release = resolve; });
  // The live check takes seconds on a real server: hold it back here.
  await page.route(LIVE, async route => { await held; await route.fulfill({ json: { harnesses: [{ id: 'codex', state: 'ok', canLogin: true }] } }); });
  await openProviders(page);
  const codex = page.locator('[data-program-row="codex"]');
  await expect(codex).toContainText('Nicht angemeldet', { timeout: 2000 });
  await expect(page.locator('.st-programs .st-load')).toHaveCount(0);
  release();
  await expect(codex).not.toContainText('Nicht angemeldet');
  await expect(codex).toContainText('Angemeldet');
});

test('programs: a live check that ends after a sign-out does not bring "Angemeldet" back', async ({ page }) => {
  const signedIn = { harnesses: [{ id: 'codex', state: 'ok', canLogin: true }] };
  await page.route(KNOWN, route => route.fulfill({ json: { ...signedIn, cached: true, checkedAt: 1 } }));
  let release, signedOut = false, first = true;
  const held = new Promise(resolve => { release = resolve; });
  // The first live check started before the sign-out and ends after it, with the answer from before.
  await page.route(LIVE, async route => {
    if (first) { first = false; await held; return route.fulfill({ json: signedIn }); }
    return route.fulfill({ json: { harnesses: [{ id: 'codex', state: signedOut ? 'login' : 'ok', canLogin: true }] } });
  });
  await page.route(url => url.pathname === '/api/harnesses/codex/login', route => { signedOut = true; return route.fulfill({ json: { ok: true } }); });
  await openProviders(page);
  const codex = page.locator('[data-program-row="codex"]');
  await expand(codex);
  await codex.getByRole('button', { name: 'Abmelden' }).click();
  await page.getByRole('alertdialog', { name: 'Codex abmelden?' }).getByRole('button', { name: 'Abmelden' }).click();
  await expect(codex).toContainText('Nicht angemeldet');
  release();
  await page.waitForTimeout(300);
  await expect(codex).toContainText('Nicht angemeldet');
  await expect(codex).toContainText('Codex ist abgemeldet.');
});

test('programs: one main action each, sign-in stops at the link, Abmelden asks first', async ({ page }) => {
  await openProviders(page);
  const row = id => page.locator(`[data-program-row="${id}"]`);
  await expect(row('codex')).toContainText('Angemeldet');
  await expect(row('codex').locator('svg.brand-logo[viewBox="0 0 24 24"]')).toBeVisible();
  await expect(page.getByText('Programm für neue Orbis')).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Programme aktualisieren' })).toHaveCount(0);
  await expect(row('claude').getByRole('button', { name: 'Anmelden' })).toBeVisible();
  for (const id of ['claude', 'codex', 'cursor', 'antigravity']) await expect(row(id).getByRole('button')).toHaveCount(1);
  await expect(page.locator('.pv-body')).not.toContainText('Composio');
  await page.screenshot({ path: test.info().outputPath('programs.png') });

  const toggle = row('claude').getByRole('button', { name: 'Anmelden' });
  await toggle.press('Enter');
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');
  // Two equal ways: account and API key look the same, and neither is the main button.
  await expect(row('claude').locator('.pv-way > b')).toHaveText(['Konto', 'API-Schlüssel']);
  await expect(row('claude').locator('.btn.primary')).toHaveCount(0);
  const [account, key] = await row('claude').locator('.pv-way').evaluateAll(ways => ways.map(way => { const { width, height } = way.getBoundingClientRect(); return { width, height, background: getComputedStyle(way).backgroundColor }; }));
  expect(account).toEqual(key);
  await expect(page.locator('.lg-dialog')).toHaveCount(0);
  await page.keyboard.press('Tab');
  await expect(row('claude').locator('[data-login]')).toBeFocused();
  await page.keyboard.press('Enter');
  const dialog = page.getByRole('dialog', { name: 'Claude Code anmelden' });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole('button', { name: /Im Browser öffnen|Erneut öffnen/ })).toBeEnabled();
  await expect(dialog.locator('.lg-input')).toBeVisible(); // the field for the code from the browser
  await dialog.getByRole('button', { name: 'Abbrechen' }).click();
  await expect(dialog).toHaveCount(0);

  await expand(row('codex'));
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  await row('codex').getByRole('button', { name: 'Abmelden' }).click();
  const confirm = page.getByRole('alertdialog', { name: 'Codex abmelden?' });
  await expect(confirm).toContainText('erst wieder');
  await confirm.getByRole('button', { name: 'Abmelden' }).click();
  await expect(row('codex')).toContainText('Nicht angemeldet');
  await expect(row('codex').getByRole('button', { name: 'Anmelden' })).toBeVisible();
  await expect(row('codex')).toContainText('gib ihn im Browser ein');
  signCodexIn();
});

test('own key: a wrong-looking key is refused with a plain reason', async ({ page }) => {
  await openProviders(page, 'programs');
  const row = page.locator('[data-program-row="claude"]');
  await editKey(row);
  await row.locator('input[type="password"]').fill('abc123');
  await row.getByRole('button', { name: 'Speichern' }).click();
  await expect(row.locator('[role="alert"]')).toContainText('sk-ant-');
  await row.getByRole('button', { name: 'Abbrechen' }).click();
  await expect(row.locator('input[type="password"]')).toHaveCount(0);
});

test('plugins: Composio opens inline and an empty key asks for the key', async ({ page }) => {
  await page.request.delete('/api/setup/composio'); // a key that an earlier spec or run saved would leave nothing to set up
  await openProviders(page, 'plugins');
  await page.getByRole('button', { name: 'Composio einrichten' }).press('Space');
  await expect(page.locator('.pv-header h1')).toHaveText('Plugins');
  const card = page.locator('.pv-composio');
  await expect(card.locator('.pv-steps > li')).toHaveCount(3);
  await expect(card.getByRole('link', { name: /Composio öffnen/ })).toBeVisible();
  await card.getByRole('button', { name: 'Speichern' }).click();
  await expect(card.locator('#pvComposioError')).toHaveText('Füge zuerst den Schlüssel ein.');
  await expect(card.locator('input')).toBeFocused();
  await page.screenshot({ path: test.info().outputPath('plugins-setup.png') });
});

test('plugins: in a narrow window a refused Composio key shows its reason', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await openProviders(page, 'plugins');
  await page.getByRole('button', { name: 'Composio einrichten' }).click();
  const field = page.getByLabel('Schlüssel von Composio', { exact: true });
  await field.fill('not a key');
  await field.press('Enter');
  const reason = page.locator('#pvComposioError');
  await expect(reason).toBeVisible();
  await expect(reason).toBeInViewport({ ratio: 1 });
});

test('plugins: Composio search anchor, save, detail, remove and reconnect stay on Plugins', async ({ page }) => {
  let configured = false;
  await page.route(url => url.pathname === '/api/setup/composio', route => {
    if (route.request().method() === 'PUT') configured = true;
    if (route.request().method() === 'DELETE') configured = false;
    return route.fulfill({ json: { configured, valid: configured } });
  });
  const gmail = { slug: 'gmail', name: 'Gmail', description: 'Mail' };
  await page.route(url => url.pathname === '/api/plugins', route => route.fulfill({ json: { composioConfigured: configured, plugins: configured ? [gmail] : [] } }));
  await page.route(url => url.pathname === '/api/plugins/gmail', route => route.fulfill({ json: gmail }));
  await page.route(url => url.pathname === '/api/plugins/gmail/actions', route => route.fulfill({ json: { actions: [] } }));
  await openProviders(page, 'connected');
  await openProviders(page, 'composio');
  await expect(page.getByRole('tab', { name: 'Plugins' })).toHaveAttribute('aria-selected', 'true');
  const setup = page.locator('[data-anchor="composio"]');
  await setup.locator('input').fill('test-only-value');
  await setup.getByRole('button', { name: 'Speichern' }).click();
  await expect(setup).toContainText('Composio ist eingerichtet');
  await expect(page.locator('#plSearch')).toBeVisible();
  await page.getByRole('button', { name: 'Gmail öffnen' }).click();
  await expect(page.locator('.pl-detail-header h1')).toHaveText('Gmail');
  await expect(setup).toBeHidden();
  await openProviders(page, 'composio');
  // Working: no menu behind "Verwalten", one plain "Abmelden" that asks first.
  await expect(setup.getByRole('button', { name: 'Verwalten' })).toHaveCount(0);
  await expect(setup.getByRole('button')).toHaveCount(1);
  await setup.getByRole('button', { name: 'Abmelden' }).click();
  await page.getByRole('alertdialog', { name: 'Composio abmelden?' }).getByRole('button', { name: 'Abmelden' }).click();
  await expect(page.locator('#plSearch, [data-row="gmail"]')).toHaveCount(0);
  await expect(page.locator('.pv-header h1')).toHaveText('Plugins');
  await openProviders(page, 'composio');
  await expect(setup.locator('input')).toHaveValue('');
});

test('plugins: the access menu of an action stays on its button while the page is drawn again (a sign-in that ends)', async ({ page }) => {
  await page.route(url => url.pathname === '/api/setup/composio', route => route.fulfill({ json: { configured: true, valid: true } }));
  const gmail = { slug: 'gmail', name: 'Gmail', description: 'Mail' };
  await page.route(url => url.pathname === '/api/plugins', route => route.fulfill({ json: { composioConfigured: true, plugins: [gmail] } }));
  await page.route(url => url.pathname === '/api/plugins/gmail', route => route.fulfill({ json: gmail }));
  await page.route(url => url.pathname === '/api/plugins/gmail/actions', route => route.fulfill({ json: { actions: [{ id: 'GMAIL_FETCH', label: 'Mails lesen', readOnly: true, access: 'allowed' }] } }));
  await page.route('**/api/plugins/gmail/connect', route => route.fulfill({ json: { status: 'pending', url: 'https://example.com/login' } }));
  let status = 'pending';
  await page.route(url => url.pathname === '/api/plugins/gmail/status', route => route.fulfill({ json: { connectionStatus: status } }));
  await openProviders(page, 'composio');
  await page.getByRole('button', { name: 'Gmail öffnen' }).click();
  await page.locator('.pl-detail-header [data-connect="gmail"]').click();
  await expect(page.locator('.pl-detail-header [data-connect="gmail"]')).toBeDisabled(); // waiting for the sign-in
  const access = page.locator('[data-access="GMAIL_FETCH"]');
  await access.click();
  const menu = page.getByRole('menu', { name: 'Zugriff für diese Aktion' });
  await expect(menu).toBeVisible();
  const old = await access.elementHandle();
  // The sign-in is cancelled at the provider: the next check draws the page again (an error band, the detail once more).
  status = 'failed';
  await expect(page.locator('.pl-body [role="alert"]')).toBeVisible({ timeout: 8000 });
  await expect(menu).toBeVisible();
  expect(await old.evaluate(node => node.isConnected)).toBe(true); // the open menu's button is still the one in the page
  await expect(access).toHaveAttribute('aria-expanded', 'true');
  await access.click(); // a second press closes it
  await expect(menu).toHaveCount(0);
  await expect(access).toHaveAttribute('aria-expanded', 'false');
  // A full repaint (the detail opened anew) draws every button new: the menu closes instead of hanging on a removed one.
  await access.click();
  await expect(menu).toBeVisible();
  const before = await access.elementHandle();
  await page.evaluate(async () => (await import('/assets/plugins.js')).openDetail('gmail'));
  await expect(menu).toHaveCount(0);
  expect(await before.evaluate(node => node.isConnected)).toBe(false);
  await expect(access).not.toHaveAttribute('aria-expanded', 'true');
});

test('English in a narrow light window: recovery, installation, plugin localisation and filtering', async ({ page, request }) => {
  const { language, theme } = await (await request.get('/api/settings')).json();
  const harnesses = [
    { id: 'claude', state: 'login', keySet: true, keyInvalid: true, canLogin: true },
    { id: 'codex', state: 'ok', canLogin: true },
    { id: 'cursor', state: 'missing' },
    { id: 'antigravity', state: 'login', reason: 'expired', canLogin: true },
  ];
  await page.route(AUTH, route => route.fulfill({ json: { harnesses } }));
  await page.route(url => url.pathname === '/api/setup/composio', route => route.fulfill({ json: { configured: true, valid: true } }));
  await page.route(url => url.pathname === '/api/plugins', route => route.fulfill({ json: {
    composioConfigured: true, categories: ['Nachrichten', 'Entwicklung'],
    plugins: [{ slug: 'gmail', name: 'Gmail', description: 'Mail', category: 'Entwicklung' }, { slug: 'slack', name: 'Slack', category: 'Nachrichten' }],
  } }));
  try {
    // Open with the target language already selected so the server event cannot race a reload.
    await page.goto('about:blank');
    await page.addInitScript(() => localStorage.setItem('orbit.lang', 'en'));
    await page.setViewportSize({ width: 820, height: 760 });
    await request.put('/api/settings', { data: { language: 'en', theme: 'light' } });
    await page.goto('/');
    await expect(page.locator('html')).toHaveAttribute('lang', 'en', { timeout: 15000 });
    await expect(page.locator('html')).toHaveAttribute('data-theme', 'light');
    await expect(page.locator('#connection')).toHaveText(/Live/);
    await openProviders(page);
    const claude = page.locator('[data-program-row="claude"]');
    await expand(claude);
    await expect(claude.getByLabel('API key from Anthropic')).toBeVisible();
    await expect(claude.getByRole('button', { name: 'Remove key' })).toBeVisible();
    await expand(page.locator('[data-program-row="cursor"]'));
    await expect(page.locator('[data-install]')).toHaveText('Install missing programs (1)');
    await page.locator('[data-program-row="antigravity"]').getByRole('button', { name: 'Sign in again' }).click();
    await expect(page.locator('.pv-login-steps')).toContainText('Google account');
    await page.screenshot({ path: test.info().outputPath('programs-light-en.png') });
    await openProviders(page, 'plugins');
    await expect(page.getByRole('button', { name: 'Connect Slack' })).toBeVisible();
    await page.getByRole('radio', { name: 'Development' }).click();
    await expect(page.getByRole('button', { name: 'Connect Slack' })).toHaveCount(0); // the whole store is in the page
    await expect(page.getByRole('button', { name: 'Connect Gmail' })).toBeEnabled();
    await page.screenshot({ path: test.info().outputPath('plugins-light-en.png') });
  } finally {
    await page.goto('about:blank');
    await request.put('/api/settings', { data: { language: language || 'de', theme: theme || 'dark' } });
  }
});

test('own MCP server: add with a plain form, then remove after a question', async ({ page, browserName }) => {
  const name = `test-${browserName}`;
  await openProviders(page, 'plugins');
  await page.getByRole('button', { name: 'Eigenen MCP-Server hinzufügen' }).click();
  const form = page.getByRole('dialog', { name: 'MCP-Server hinzufügen' });
  await form.locator('#pvServerName').fill(`${name} !`);
  await expect(form.locator('#pvServerName')).toHaveValue(`${name}-`); // only letters, digits and dashes
  await form.locator('#pvServerName').fill(name);
  await form.locator('#pvServerUrl').fill('http://example.com/mcp');
  await form.getByRole('button', { name: 'Hinzufügen' }).click();
  await expect(form.locator('#pvServerError')).toContainText('https://');
  await form.locator('#pvServerUrl').fill('https://example.com/mcp');
  await form.locator('#pvServerName').fill(`${name}_`); // no Orbi could call its tools
  await form.getByRole('button', { name: 'Hinzufügen' }).click();
  await expect(form.locator('#pvServerError')).toContainText('kein _ am Ende');
  await form.locator('#pvServerName').fill(name);
  await form.getByRole('button', { name: 'Hinzufügen' }).click();
  await expect(form).toHaveCount(0);
  const entry = page.locator('.pv-body .st-row', { hasText: name });
  await expect(page.getByRole('tab', { name: 'Verbunden' })).toHaveAttribute('aria-selected', 'true'); // the new server is shown there
  await expect(entry).toContainText('https://example.com/mcp');
  await entry.locator('.pl-open').click({ position: { x: 24, y: 12 } }); // left of the buttons
  await expect(page.getByRole('heading', { name, exact: true })).toBeVisible();
  await expect(entry).toBeHidden(); // the detail page is alone
  // The page is redrawn (an answer arrives) while the mouse is down: the press still counts, once.
  let box; // the list of the new server may just redraw the page
  await expect.poll(async () => { box = await page.locator('.pl-back').boundingBox(); return box; }).not.toBeNull();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.evaluate(() => { const body = document.querySelector('.pl-body'), html = body.innerHTML; body.innerHTML = html; });
  await page.mouse.up();
  await entry.getByRole('button', { name: 'Entfernen' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Entfernen' }).click();
  await expect(entry).toHaveCount(0);
});

test('a signed-out program in the chat offers "Jetzt anmelden"', async ({ page, request }) => {
  const bot = (await (await request.get('/api/bots')).json()).find(item => item.harness === 'claude');
  test.skip(!bot, 'no Orbi on Claude Code');
  await request.post(`/api/bots/${bot.id}/messages`, { data: { text: 'Hallo' } });
  await page.goto(`/#bot=${bot.id}`);
  const card = page.locator('.chat-card.hint', { hasText: 'nicht angemeldet' }).last();
  await expect(card).toBeVisible({ timeout: 20000 });
  await card.getByRole('button', { name: 'Jetzt anmelden' }).click();
  const dialog = page.getByRole('dialog', { name: 'Claude Code anmelden' });
  await expect(dialog).toBeVisible();
  await dialog.getByRole('button', { name: 'Abbrechen' }).click();
});

test('sign-in: a network blip keeps polling; cancelling before the answer ends the login', async ({ page }) => {
  await openProviders(page);
  let polls = 0, release, deleted = 0;
  const gate = new Promise(resolve => { release = resolve; });
  await page.route('**/api/harnesses/claude/login', async route => { await gate; await route.fulfill({ json: { id: 'fake1' } }); });
  await page.route('**/api/logins/fake1', async route => {
    if (route.request().method() === 'DELETE') { deleted++; return route.fulfill({ json: {} }); }
    polls++;
    if (polls <= 4) return route.abort(); // longer than a hiccup: a new Wi-Fi, a tunnel that connects again
    return route.fulfill({ json: { id: 'fake1', status: 'running', url: 'https://example.com/login' } });
  });
  await startClaude(page);
  const dialog = page.getByRole('dialog', { name: 'Claude Code anmelden' });
  await dialog.getByRole('button', { name: 'Abbrechen' }).click(); // before the POST answered
  release();
  await expect.poll(() => deleted).toBe(1);
  await page.waitForTimeout(2000);
  expect(polls).toBe(0); // no endless interval after cancelling
  // second run: the first polls fail on the network, the sign-in on the server goes on and so does the dialog
  await page.unroute('**/api/harnesses/claude/login');
  await page.route('**/api/harnesses/claude/login', route => route.fulfill({ json: { id: 'fake1' } }));
  await startClaude(page);
  await expect.poll(() => polls, { timeout: 15_000 }).toBeGreaterThanOrEqual(5);
  await expect(dialog.getByRole('button', { name: 'Im Browser öffnen' })).toBeEnabled();
  await expect(dialog.getByRole('alert')).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Abbrechen' }).click();
});

test('own key: a failed save and a click on the empty card keep the typed key, stored nowhere else', async ({ page }) => {
  const key = `sk-ant-${'a'.repeat(30)}`;
  await page.route('**/api/harnesses/claude/key', route => route.fulfill({ status: 500, contentType: 'application/json', body: '{"error":"boom"}' }));
  await openProviders(page, 'programs');
  const row = page.locator('[data-program-row="claude"]'), input = row.locator('input[type="password"]');
  await editKey(row);
  await input.fill(key);
  await page.locator('[data-program-row="codex"] .st-text > b').click(); // no control: nothing happens
  await row.getByRole('button', { name: 'Speichern' }).click();
  await expect(row.locator('[role="alert"]')).toBeVisible();
  await expect(input).toHaveValue(key);
  expect(await page.evaluate(() => JSON.stringify({ ...localStorage, ...sessionStorage }) + document.documentElement.outerHTML)).not.toContain(key);
  await row.getByRole('button', { name: 'Abbrechen' }).click();
  await editKey(row);
  await expect(input).toHaveValue(''); // Abbrechen forgets it
});

test('own MCP server: Ändern keeps arguments with spaces and every header', async ({ page, request, browserName }) => {
  const command = `cmd-${browserName}`, remote = `web-${browserName}`, secrets = [`A ${browserName}`, `B ${browserName}`];
  const created = [];
  for (const name of secrets) created.push(await (await request.post('/api/secrets', { data: { name, kind: 'api_key', values: { value: 'x' } } })).json());
  const headers = [{ name: 'Authorization', secret: secrets[0] }, { name: 'X-Team', secret: secrets[1] }];
  expect((await request.post('/api/mcp', { data: { name: command, kind: 'command', command: 'node', args: ['/data/My Files', '-y'] } })).ok()).toBe(true);
  expect((await request.post('/api/mcp', { data: { name: remote, kind: 'https', url: 'https://example.com/mcp', headers } })).ok()).toBe(true);
  const server = async name => (await (await request.get('/api/mcp')).json()).find(entry => entry.name === name);
  await openProviders(page, 'connected');
  const change = name => page.locator('.pv-own .st-row', { hasText: name }).getByRole('button', { name: 'Ändern' }).click();
  const form = page.locator('.pv-server-form');
  const save = async () => { await form.getByRole('button', { name: 'Speichern' }).click(); await expect(form).toHaveCount(0); };

  await change(command);
  await save();
  expect((await server(command)).args).toEqual(['/data/My Files', '-y']);
  await change(command);
  await form.locator('#pvServerArgs').fill('/data/My Files -y --new');
  await save();
  expect((await server(command)).args).toEqual(['/data/My Files', '-y', '--new']);
  await change(remote);
  await form.locator('#pvServerUrl').fill('https://example.com/new');
  await save();
  expect(await server(remote)).toMatchObject({ url: 'https://example.com/new', headers });

  // The vault list fails: no form, so no save without the headers.
  await page.route('**/api/secrets', route => route.fulfill({ status: 500, contentType: 'application/json', body: '{"error":"boom"}' }));
  await change(remote);
  await expect(page.getByText('Der Tresor konnte nicht geladen werden.')).toBeVisible();
  await expect(form).toHaveCount(0);
  await page.unroute('**/api/secrets');

  // A kept header whose vault entry is gone is refused before the old server is removed.
  await request.delete(`/api/secrets/${created[1].id}`);
  await change(remote);
  await form.getByRole('button', { name: 'Speichern' }).click();
  await expect(form.locator('#pvServerError')).toContainText(`„${secrets[1]}“ fehlt`);
  expect(await server(remote)).toMatchObject({ headers });
  await form.getByRole('button', { name: 'Abbrechen' }).click();

  // The question before removing says what becomes of the key.
  await page.locator('.pv-own .st-row', { hasText: remote }).getByRole('button', { name: 'Entfernen' }).click();
  const question = page.getByRole('alertdialog');
  await expect(question).toContainText('Sein Zugangsschlüssel bleibt im Tresor');
  await question.getByRole('button', { name: 'Abbrechen' }).click();

  // The change fails, the put-back works: the next save still finds the server.
  let posts = 0;
  const failFirst = route => route.request().method() === 'POST' && ++posts === 1 ? route.fulfill({ status: 500, contentType: 'application/json', body: '{"error":"boom"}' }) : route.continue();
  await page.route('**/api/mcp', failFirst);
  await change(command);
  await form.getByRole('button', { name: 'Speichern' }).click();
  await expect(form.locator('#pvServerError')).not.toBeEmpty();
  await expect(form.locator('#pvServerError')).not.toContainText('nicht wiederhergestellt');
  await save();
  expect((await server(command)).args).toEqual(['/data/My Files', '-y', '--new']);
  await page.unroute('**/api/mcp', failFirst);

  // Both fail: the form says so, and saving again brings the server back.
  let down = true;
  await page.route('**/api/mcp', route => down && route.request().method() === 'POST' ? route.fulfill({ status: 500, contentType: 'application/json', body: '{"error":"boom"}' }) : route.continue());
  await change(command);
  await form.getByRole('button', { name: 'Speichern' }).click();
  await expect(form.locator('#pvServerError')).toContainText('konnte nicht wiederhergestellt werden');
  down = false;
  await save();
  expect(await server(command)).toBeTruthy();
  for (const name of [command, remote]) await request.delete(`/api/mcp/${(await server(name)).id}`);
  await request.delete(`/api/secrets/${created[0].id}`);
});

test('own key: the error stays next to the link to the key page', async ({ page }) => {
  await openProviders(page, 'programs');
  const row = page.locator('[data-program-row="claude"]');
  await editKey(row);
  await row.locator('input[type="password"]').fill('abc123');
  await row.getByRole('button', { name: 'Speichern' }).click();
  await expect(row.locator('[role="alert"]')).toContainText('sk-ant-');
  await expect(row.getByRole('link', { name: 'Schlüssel bei Anthropic holen' })).toBeVisible();
  await row.getByRole('button', { name: 'Abbrechen' }).click();
});

test('own key: a typed key survives opening the key field of another program', async ({ page }) => {
  await openProviders(page, 'programs');
  const claude = page.locator('[data-program-row="claude"]'), cursor = page.locator('[data-program-row="cursor"]');
  await editKey(claude);
  await claude.locator('input[type="password"]').fill('sk-ant-typed-not-saved');
  await editKey(cursor);
  await cursor.getByRole('button', { name: 'Abbrechen' }).click();
  await editKey(claude);
  await expect(claude.locator('input[type="password"]')).toHaveValue('sk-ant-typed-not-saved');
  await claude.getByRole('button', { name: 'Abbrechen' }).click();
});

test('own key: saving a changed key says so in the row', async ({ page, request }) => {
  await request.put('/api/harnesses/claude/key', { data: { key: `sk-ant-${'a'.repeat(30)}` } });
  await openProviders(page, 'programs');
  const row = page.locator('[data-program-row="claude"]');
  await expand(row);
  // When a preceding chat run rejected the key, opening the row already shows its replacement field.
  if (await row.locator('[data-key-edit]').count()) await row.getByRole('button', { name: 'Schlüssel ändern', exact: true }).click();
  await row.locator('input[type="password"]').fill(`sk-ant-${'b'.repeat(30)}`);
  await row.getByRole('button', { name: 'Speichern' }).click();
  await expect(row.locator('.pv-note')).toHaveText('Gespeichert. Ob der Schlüssel stimmt, zeigt der erste Auftrag.');
  await row.getByRole('button', { name: 'Schlüssel entfernen' }).click();
  await page.getByRole('alertdialog', { name: 'Schlüssel entfernen?' }).getByRole('button', { name: 'Entfernen' }).click();
  await expect(row.locator('.pv-note')).toHaveText('Schlüssel entfernt.');
  await request.put('/api/settings', { data: { defaultHarness: 'claude' } });
});

test('sign-in: a sign-in that never gets ready says so; a sent code hides "Wartet auf dich im Browser"', async ({ page }) => {
  test.setTimeout(90_000); // slow real fetches between the fake-clock steps on a loaded machine
  await page.clock.install();
  // The dialog gives each status read 10 s on the fake clock, and three failed reads end the polling. A jump must
  // never outrun a real read, so every poll-sized step (1.5 s) waits for the status response it triggers.
  const isStatus = response => response.request().method() === 'GET' && new URL(response.url()).pathname === '/api/logins/fake2';
  const settle = async response => { await response.finished(); await page.evaluate(() => 0); }; // the dialog has rendered and armed its next poll
  const advance = async ms => {
    for (let left = ms; left > 0; left -= 1500) {
      const read = page.waitForResponse(isStatus);
      await page.clock.runFor(Math.min(1500, left));
      await settle(await read);
    }
  };
  await page.reload();
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await openProviders(page);
  let state = { id: 'fake2', status: 'running', url: null, needsCode: false };
  await page.route('**/api/harnesses/claude/login', route => route.fulfill({ json: { id: 'fake2' } }));
  await page.route('**/api/logins/fake2/input', route => route.fulfill({ json: {} }));
  await page.route('**/api/logins/fake2', route => route.fulfill({ json: route.request().method() === 'DELETE' ? {} : state }));
  const first = page.waitForResponse(isStatus); // the dialog reads the status once right away
  await startClaude(page);
  await settle(await first);
  const dialog = page.getByRole('dialog', { name: 'Claude Code anmelden' });
  await advance(3000);
  await expect(dialog.getByRole('alert')).toHaveCount(0);
  await advance(21000);
  await expect(dialog.getByRole('alert')).toContainText('dauert zu lange');
  // The link arrives late after all: the warning goes.
  state = { ...state, url: 'https://example.com/login', needsCode: true };
  await advance(2000);
  await expect(dialog.getByRole('alert')).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Im Browser öffnen' }).click();
  await advance(2000);
  await expect(dialog.locator('.lg-wait')).toBeVisible();
  await dialog.locator('.lg-input input').fill('wrong-code');
  await dialog.getByRole('button', { name: 'Weiter' }).click();
  await expect(dialog.locator('.lg-text')).toHaveText('Code wird geprüft …', { timeout: 20_000 });
  // While the code is checked something turns, and the tile does not stop breathing after a few seconds.
  await expect(dialog.locator('.lg-waiting .loading-ring')).toBeVisible();
  expect(await dialog.locator('.lg-halo').evaluate(e => getComputedStyle(e).animationIterationCount)).toBe('infinite');
  await advance(2000);
  await expect(dialog.locator('.lg-wait')).toBeHidden();
  await advance(30000); // the program itself may take this long: the code may still be fine
  await expect(dialog.locator('.lg-text')).toHaveText('Code wird geprüft …');
  await expect(dialog.getByRole('alert')).toHaveCount(0);
  await advance(11000); // now it is not confirmed
  await expect(dialog.locator('.lg-text')).toHaveText('Der Code wurde nicht bestätigt.');
  await advance(3000); // the next polls keep that line
  await expect(dialog.locator('.lg-text')).toHaveText('Der Code wurde nicht bestätigt.');
  await dialog.getByRole('button', { name: 'Abbrechen' }).click();
});

test('sign-in: an Enter too early and a click beside the window do not end it; the keyboard waits in the code field', async ({ page }) => {
  await openProviders(page);
  const ended = [], sent = [];
  let state = { id: 'fake3', status: 'running', url: null, needsCode: false };
  await page.route('**/api/harnesses/claude/login', route => route.fulfill({ json: { id: 'fake3' } }));
  await page.route('**/api/logins/fake3/input', route => { sent.push(route.request().postDataJSON().text); return route.fulfill({ json: {} }); });
  await page.route('**/api/logins/fake3', route => {
    if (route.request().method() === 'DELETE') ended.push(1);
    return route.fulfill({ json: route.request().method() === 'DELETE' ? {} : state });
  });
  await startClaude(page);
  const dialog = page.getByRole('dialog', { name: 'Claude Code anmelden' });
  await expect(dialog).toBeVisible();
  await page.keyboard.press('Enter'); // nothing is ready yet: the only button that works is "Abbrechen"
  state = { ...state, url: 'https://example.com/login', needsCode: true };
  const open = dialog.getByRole('button', { name: 'Im Browser öffnen' });
  await expect(open).toBeFocused();
  await page.keyboard.press('Enter');
  const field = dialog.getByLabel('Code aus dem Browser');
  await expect(field).toBeFocused();
  // Back from the browser, the first click often lands beside the window.
  await page.waitForTimeout(600); // a new dialog ignores such a click for half a second
  await page.mouse.click(20, 400);
  await expect(dialog).toBeVisible();
  await field.fill('a-code');
  await field.press('Enter');
  await expect(dialog.locator('.lg-text')).toHaveText('Code wird geprüft …');
  expect(ended).toHaveLength(0);
  expect(sent).toEqual(['a-code']);
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect.poll(() => ended.length).toBe(1);
});

test('sign-in: half a code or an address is named at once, and the next code goes to the same sign-in', async ({ page }) => {
  await openProviders(page);
  const asks = 'https://example.com/login\n Paste code here\n >';
  let state = { id: 'fake4', status: 'running', url: 'https://example.com/login', needsCode: true, tail: asks };
  // The words of Claude Code 2.1.352.
  const answers = {
    half: " >\n ✘ That doesn't look like the full code.\n   Copy all of it, including the # in the middle.",
    'https://example.com/callback': " >\n ✘ That's a web address, not the code.\n   If it's a sign-in link, open it in your browser.",
    'whole#code': ' This will guide you\n ✽ Finishing sign-in…',
  };
  await page.route('**/api/harnesses/claude/login', route => route.fulfill({ json: { id: 'fake4' } }));
  await page.route('**/api/logins/fake4/input', route => { state = { ...state, tail: answers[route.request().postDataJSON().text] }; return route.fulfill({ json: {} }); });
  await page.route('**/api/logins/fake4', route => route.fulfill({ json: route.request().method() === 'DELETE' ? {} : state }));
  await startClaude(page);
  const dialog = page.getByRole('dialog', { name: 'Claude Code anmelden' });
  await dialog.getByRole('button', { name: 'Im Browser öffnen' }).click();
  const field = dialog.getByLabel('Code aus dem Browser');
  for (const [text, reason] of [['half', 'Das ist nicht der ganze Code.'], ['half', 'Das ist nicht der ganze Code.'], ['https://example.com/callback', 'Das ist eine Internetadresse']]) {
    await field.fill(text);
    await field.press('Enter');
    await expect(dialog.locator('.lg-text')).toHaveText('Code wird geprüft …');
    await expect(dialog.getByRole('alert')).toContainText(reason);
    await expect(field).toBeFocused();
  }
  await field.fill('whole#code');
  await field.press('Enter');
  await page.waitForTimeout(3500); // two more reads
  await expect(dialog.locator('.lg-text')).toHaveText('Code wird geprüft …');
  await expect(dialog.getByRole('alert')).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Abbrechen' }).click();
});

// Screenshots for a review go where PROVIDERS_SHOTS says, else next to the test's own output.
const shot = (name, theme) => process.env.PROVIDERS_SHOTS ? join(process.env.PROVIDERS_SHOTS, `providers-${name}-${theme}.png`) : test.info().outputPath(`${name}-${theme}.png`);

test('Verwalten: account facts without "Genutzt von"; a held-back Google account is verified, not signed in again', async ({ page, request }) => {
  const harnesses = [
    { id: 'claude', state: 'ok', canLogin: true, keySet: false, account: { email: 'claude@example.com', plan: 'Max 5x', method: 'claude' } },
    { id: 'codex', state: 'ok', canLogin: true, keySet: false, account: { email: 'codex@example.com', plan: 'Pro', method: 'chatgpt' } },
    { id: 'cursor', state: 'ok', canLogin: true, keySet: false, account: { email: 'cursor@example.com' } },
    { id: 'antigravity', state: 'login', reason: 'verify', verifyUrl: 'https://accounts.google.com/v3/signin/continue?plt=TEST-ONLY', canLogin: true, keySet: false, account: { email: 'google@example.com', method: 'google' } },
  ];
  await page.route(AUTH, route => route.fulfill({ json: { harnesses } }));
  const { theme } = await (await request.get('/api/settings')).json();
  try {
    for (const look of ['dark', 'light']) {
      await request.put('/api/settings', { data: { theme: look } });
      await page.reload();
      await expect(page.locator('html')).toHaveAttribute('data-theme', look);
      await openProviders(page);
      const row = id => page.locator(`[data-program-row="${id}"]`);
      for (const id of ['claude', 'codex', 'cursor', 'antigravity']) await expect(row(id).getByRole('button')).toHaveCount(1);
      await expect(row('antigravity')).toContainText('Google-Konto bestätigen');
      await expand(row('claude'));
      const facts = row('claude').locator('.pv-facts');
      await expect(facts).toContainText('claude@example.com');
      await expect(facts).toContainText('Max 5x');
      await expect(facts).toContainText('Claude-Konto');
      await expect(facts.locator('[data-models="claude"]')).toHaveText(/^[^,]+(, [^,]+){3} und \d+ weitere$/); // the fake program's models: four names, then the count
      await expect(row('claude').getByRole('button', { name: 'Abmelden' })).toBeVisible();
      await expect(page.locator('.pv-programs')).not.toContainText('Genutzt von');
      await page.locator('.pv-programs').screenshot({ path: shot('verwalten', look) });

      await row('antigravity').getByRole('button', { name: 'Bestätigen' }).click();
      const google = row('antigravity');
      await expect(google.locator('.pv-facts')).toContainText('google@example.com');
      await expect(google.getByRole('link', { name: /Bei Google bestätigen/ })).toHaveAttribute('href', harnesses[3].verifyUrl);
      await expect(google.getByRole('button', { name: 'Anmeldung starten' })).toHaveCount(0); // a new sign-in changes nothing
      await page.locator('.pv-programs').screenshot({ path: shot('google-verify', look) });
      harnesses[3] = { id: 'antigravity', state: 'ok', canLogin: true, keySet: false, account: { email: 'google@example.com', method: 'google' } };
      await google.getByRole('button', { name: 'Erneut prüfen' }).click();
      await expect(google.locator('.pv-note')).toHaveText('Antigravity ist bereit.');
      await expect(google).toContainText('Angemeldet');
      harnesses[3] = { ...harnesses[3], state: 'login', reason: 'verify', verifyUrl: 'https://accounts.google.com/v3/signin/continue?plt=TEST-ONLY' };
    }
  } finally {
    await request.put('/api/settings', { data: { theme: theme || 'dark' } });
  }
});

test('Composio and the MCP server form look plain: one Abmelden, no folds, technical labels', async ({ page, request }) => {
  await page.route(url => url.pathname === '/api/setup/composio', route => route.fulfill({ json: { configured: true, valid: true } }));
  await page.route(url => url.pathname === '/api/plugins', route => route.fulfill({ json: { composioConfigured: true, plugins: [] } }));
  const { theme } = await (await request.get('/api/settings')).json();
  try {
    for (const look of ['dark', 'light']) {
      await request.put('/api/settings', { data: { theme: look } });
      await page.reload();
      await expect(page.locator('html')).toHaveAttribute('data-theme', look);
      await openProviders(page, 'plugins');
      const composio = page.locator('[data-anchor="composio"]');
      await expect(composio).toContainText('Composio ist eingerichtet');
      await expect(composio.getByRole('button')).toHaveText(['Abmelden']);
      await page.waitForTimeout(400); // the settings page fades in
      await composio.screenshot({ path: shot('composio', look) });

      await page.getByRole('button', { name: 'Eigenen MCP-Server hinzufügen' }).click();
      const form = page.getByRole('dialog', { name: 'MCP-Server hinzufügen' });
      await expect(form.locator('details, summary')).toHaveCount(0);
      await expect(form.getByRole('tab', { name: 'HTTP' })).toBeVisible();
      await expect(form.locator('#pvServerHeader')).toBeVisible(); // the optional header is always in view
      await expect(form.locator('#pvServerKey')).toBeVisible();
      await expect(form.getByText('Wie erreicht OrbitBot')).toHaveCount(0);
      await form.screenshot({ path: shot('server-http', look) });
      await form.getByRole('tab', { name: 'stdio' }).click();
      await expect(form.locator('#pvServerCommand')).toBeVisible();
      await expect(form.locator('#pvServerArgs')).toBeVisible();
      await form.locator('#pvServerName').fill('x');
      await form.getByRole('button', { name: 'Hinzufügen' }).click();
      await expect(form.locator('#pvServerError')).toHaveText('Befehl fehlt.');
      await form.screenshot({ path: shot('server-stdio', look) });
      await form.getByRole('button', { name: 'Abbrechen' }).click();
    }
  } finally {
    await request.put('/api/settings', { data: { theme: theme || 'dark' } });
  }
});

test('programs: an update that waits for room on the server says so', async ({ page }) => {
  await page.route(url => url.pathname === '/api/state', async route => {
    const response = await route.fetch();
    await route.fulfill({ response, json: { ...await response.json(), updateWaits: { freeGb: 1, needGb: 6 } } });
  });
  await page.reload();
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await openProviders(page);
  await expect(page.locator('[data-update-waits]')).toContainText('nur 1 GB frei, es braucht 6 GB');
});

test('plugins: the whole store is there, without "Mehr laden", and search and category work without a request', async ({ page }) => {
  const plugins = [
    { slug: 'gmail', name: 'Gmail', description: 'Mail', category: 'Nachrichten' },
    ...Array.from({ length: 450 }, (_, index) => ({ slug: `app_${index}`, name: `App ${index}`, description: 'Test app', category: index === 400 ? 'Finanzen' : 'Weitere' })),
  ];
  let asked = 0;
  await page.route(url => url.pathname === '/api/plugins', route => { asked++; return route.fulfill({ json: { composioConfigured: true, known: true, categories: ['Nachrichten', 'Finanzen', 'Weitere'], plugins } }); });
  await openProviders(page, 'plugins');
  const rows = page.locator('.pl-list > .pl-row');
  await expect(rows.first()).toContainText('Gmail');
  await expect(page.getByRole('button', { name: 'Mehr laden' })).toHaveCount(0);
  const before = asked;
  await page.locator('#plSearch').fill('app 400');
  await expect(rows).toHaveCount(1);
  await page.locator('#plSearch').fill('');
  // Exact: a sidebar row that says "Alles klar" is a button named like that too.
  await page.getByRole('radio', { name: 'Finanzen', exact: true }).click();
  await expect(rows).toHaveCount(1);
  await page.getByRole('radio', { name: 'Alle', exact: true }).click();
  // The end of the list comes near: the next rows follow by themselves, down to the last one.
  await expect.poll(() => page.evaluate(() => {
    const view = document.querySelector('.pl').closest('.st-scroll');
    view.scrollTop = view.scrollHeight;
    return !!document.querySelector('[data-row="app_449"]');
  }), { timeout: 20_000, intervals: [100] }).toBe(true);
  expect(asked).toBe(before);
});

test('plugins: the page "Mac" exists in the Mac app only, and reads the state again when the window comes back', async ({ page }) => {
  await openProviders(page, 'plugins');
  await expect(page.locator('.pv-tabs')).toBeVisible();
  await expect(page.locator('.pv-tabs').getByText('Mac', { exact: true })).toHaveCount(0);
  await page.addInitScript(() => {
    window.__rows = [{ id: 'calendar', name: 'Kalender', status: 'ask' }, { id: 'mail', name: 'Mail', status: 'denied' }, { id: 'x', name: 'Fehlt', status: 'missing' }, { id: 'notes', name: 'Notizen', status: 'granted', lastSeen: true }, { id: 'photos', name: 'Fotos', status: 'ask' }];
    window.__TAURI__ = { core: { invoke: async (command, args) => {
      if (command === 'mac_apps') return window.__rows;
      if (command === 'mac_app_connect' && args.id === 'photos') throw 'Fotos startet zu langsam. Versuch es noch einmal.';
      if (command === 'mac_app_connect') return { ...window.__rows.find(row => row.id === args.id), status: 'granted' };
      return null;
    } } };
  });
  await page.reload();
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await openProviders(page, 'mac');
  const card = id => page.locator(`.pv-mac-app[data-app="${id}"]`);
  await expect(card('mail')).toContainText('abgelehnt');
  await expect(card('x').getByRole('button')).toHaveCount(0);
  await expect(card('notes')).toContainText('Zuletzt verbunden'); // closed app: what was last seen, not "Verbunden"
  await expect(card('notes')).toContainText('gerade zu');
  await card('photos').getByRole('button', { name: 'Fotos verbinden' }).click();
  await expect(card('photos').getByRole('alert')).toHaveText('Fotos startet zu langsam. Versuch es noch einmal.');
  await expect(card('photos').getByRole('button')).toBeEnabled();
  // One question at a time: the other buttons wait, and the keyboard gets its place back.
  await page.evaluate(() => { const real = window.__TAURI__.core.invoke; window.__TAURI__.core.invoke = async (command, args) => { if (command === 'mac_app_connect' && args.id === 'calendar') await new Promise(done => { window.__answer = done; }); return real(command, args); }; });
  await card('calendar').getByRole('button', { name: 'Kalender verbinden' }).focus();
  await page.keyboard.press('Enter');
  await expect(card('mail').getByRole('button')).toBeDisabled();
  await page.evaluate(() => window.__answer());
  await expect(card('calendar')).toBeFocused();
  await expect(card('mail').getByRole('button')).toBeEnabled();
  await expect(card('calendar')).toContainText('Verbunden');
  await page.evaluate(() => { window.__rows = window.__rows.map(row => row.id === 'mail' ? { ...row, status: 'granted' } : row); window.dispatchEvent(new Event('focus')); });
  await expect(card('mail')).toContainText('Verbunden');
});

test('sign-in that fails: the real reason, one new try, or the own key', async ({ page }) => {
  let started = 0;
  await page.route(AUTH, route => route.fulfill({ json: { harnesses: [{ id: 'claude', state: 'login', canLogin: true }] } }));
  await page.route('**/api/harnesses/claude/login', route => { started++; return route.fulfill({ json: { id: `fail${started}` } }); });
  await page.route('**/api/logins/**', route => route.fulfill({ json: route.request().method() === 'DELETE' ? {} : { status: 'failed', error: 'exit status 7: callback rejected' } }));
  await openProviders(page);
  const claude = page.locator('[data-program-row="claude"]');
  await startClaude(page);
  const dialog = page.getByRole('dialog', { name: 'Claude Code anmelden' });
  await expect(dialog).toContainText('callback rejected', { timeout: 10_000 });
  await dialog.getByRole('button', { name: 'Erneut versuchen' }).click();
  await expect.poll(() => started).toBe(2);
  await expect(dialog).toHaveCount(1);
  await expect(dialog).toContainText('callback rejected', { timeout: 10_000 });
  // Three buttons: none may stick out of the dialog.
  expect(await dialog.evaluate(element => { const box = element.getBoundingClientRect(); return [...element.querySelectorAll('.dialog-footer .btn')].filter(button => !button.hidden).every(button => { const own = button.getBoundingClientRect(); return own.left >= box.left && own.right <= box.right; }); })).toBe(true);
  if (process.env.SHOTS_DIR) await dialog.screenshot({ path: `${process.env.SHOTS_DIR}/anmeldung-fehler.png` });
  await dialog.getByRole('button', { name: 'Eigenen Schlüssel nutzen' }).click();
  await expect(dialog).toHaveCount(0);
  await expect(claude.locator('[data-key-form] input')).toBeFocused();
});

test('plugins: the page "Mac" asks for an update only when the app does not know the command', async ({ page }) => {
  await page.addInitScript(() => {
    window.__failure = 'Die Systemeinstellungen antworten nicht.';
    window.__TAURI__ = { core: { invoke: async command => {
      if (command !== 'mac_apps') return null;
      if (window.__failure) throw window.__failure;
      return [{ id: 'mail', name: 'Mail', status: 'ask' }];
    } } };
  });
  await page.reload();
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await openProviders(page, 'mac');
  const alert = page.locator('.pv-body .st-error');
  await expect(alert).toBeVisible();
  await expect(alert).not.toContainText('Aktualisiere');
  await page.evaluate(() => { window.__failure = 'Command mac_apps not found'; });
  await alert.getByRole('button', { name: 'Erneut versuchen' }).click();
  await expect(alert).toContainText('Aktualisiere OrbitBot');
  await page.evaluate(() => { window.__failure = ''; });
  await alert.getByRole('button', { name: 'Erneut versuchen' }).click();
  await expect(page.locator('.pv-mac-app[data-app="mail"]')).toBeVisible();
});

test('plugins: an own server with the name of an app, many new apps and the focus survive a repaint', async ({ page }) => {
  const app = (slug, extra = {}) => ({ slug, name: slug, description: 'x', category: 'Weitere', ...extra });
  const own = app('github', { custom: true, id: 'srv1', connectionStatus: 'connected' });
  const first = [app('github'), ...Array.from({ length: 40 }, (_, index) => app(`old_${index}`)), own];
  // Far more new apps in one place than a chain of calls could take.
  const later = [app('github'), ...Array.from({ length: 40 }, (_, index) => app(`old_${index}`)), ...Array.from({ length: 12000 }, (_, index) => app(`new_${index}`)), own];
  let release;
  const gate = new Promise(resolve => { release = resolve; });
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.route(url => url.pathname === '/api/plugins', async route => {
    const known = new URL(route.request().url()).searchParams.get('known');
    if (!known) await gate;
    return route.fulfill({ json: { composioConfigured: true, known: true, categories: ['Weitere'], plugins: known ? first : later } });
  });
  await openProviders(page, 'plugins');
  await expect(page.locator('[data-key="app:github"]')).toHaveCount(1);
  await expect(page.locator('[data-key="mcp:github"]')).toHaveCount(1);
  const button = page.getByRole('button', { name: 'old_30 verbinden' });
  await button.scrollIntoViewIfNeeded();
  await button.focus();
  // Rows get their real height as they come on screen: measure once the list rests.
  let top;
  await expect(async () => {
    top = (await button.boundingBox()).y;
    await page.waitForTimeout(200);
    expect((await button.boundingBox()).y).toBe(top);
  }).toPass();
  release();
  await expect(page.locator('[data-row="new_0"]')).toHaveCount(1);
  await expect(button).toBeFocused();
  expect(Math.abs((await button.boundingBox()).y - top)).toBeLessThan(2);
  expect(errors).toEqual([]);
});

test('sign-in ended by the server: the reason stands as its own sentence', async ({ page }) => {
  await page.route(AUTH, route => route.fulfill({ json: { harnesses: [{ id: 'claude', state: 'login', canLogin: true }] } }));
  await page.route('**/api/harnesses/claude/login', route => route.fulfill({ json: { id: 'gone' } }));
  await page.route('**/api/logins/gone', route => route.fulfill({ json: route.request().method() === 'DELETE' ? {} : { status: 'failed', error: 'Die Anmeldung wurde an anderer Stelle neu gestartet.' } }));
  await openProviders(page);
  await startClaude(page);
  const dialog = page.getByRole('dialog', { name: 'Claude Code anmelden' });
  await expect(dialog.getByRole('alert')).toHaveText('Die Anmeldung wurde an anderer Stelle neu gestartet.');
});

test('plugins: an own server with the name of an app opens and is removed as itself, the app stays', async ({ page }) => {
  const app = { slug: 'github', name: 'GitHub', description: 'Code', category: 'Entwicklung' };
  let own = { ...app, name: 'github', custom: true, id: 'srv1', connectionStatus: 'connected', url: 'https://example.com/mcp' };
  await page.route(url => url.pathname === '/api/plugins', route => route.fulfill({ json: { composioConfigured: true, known: true, categories: ['Entwicklung'], plugins: own ? [app, own] : [app] } }));
  await page.route(url => url.pathname === '/api/plugins/github', route => route.fulfill({ json: new URL(route.request().url()).searchParams.get('kind') === 'mcp' ? { ...own, accounts: [] } : { ...app, accounts: [], connectionStatus: 'none' } }));
  await page.route(url => url.pathname === '/api/plugins/github/actions', route => route.fulfill({ json: { actions: [] } }));
  await page.route('**/api/mcp/srv1', route => { own = null; return route.fulfill({ json: { ok: true } }); });
  await openProviders(page, 'plugins');
  const content = page.locator('.pl');
  await page.locator('[data-open="github"][data-kind="app"]').click();
  await expect(content.getByRole('heading', { name: 'GitHub', exact: true })).toBeVisible();
  await expect(content.getByRole('button', { name: 'Verbinden', exact: true })).toBeVisible();
  await page.locator('.pl-back').click();
  await page.locator('[data-open="github"][data-kind="mcp"]').click();
  await expect(content.getByRole('heading', { name: 'github', exact: true })).toBeVisible();
  await content.getByRole('button', { name: 'Entfernen' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Entfernen' }).click();
  await expect(page.locator('[data-key="mcp:github"]')).toHaveCount(0);
  await expect(page.locator('[data-key="app:github"]')).toHaveCount(1);
});
