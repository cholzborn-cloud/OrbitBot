import { expect, test } from '@playwright/test';

// Step 8 user test, bundle "texte-entwuerfe": an unsent draft survives a reload, the Tresor groups entries by kind,
// the plugin store without Composio offers no search that does nothing. Real orbitbotd with throwaway data.

test.describe.configure({ mode: 'serial' });

const json = (body, status = 200) => ({ status, contentType: 'application/json', body: JSON.stringify(body) });

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  if (!(await (await request.get('/api/bots')).json()).length) await request.post('/api/bots', { data: { name: 'Orbi' } });
});

async function start(page) {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  return errors;
}
const settings = (page, name) => page.evaluate(target => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: target, anchor: null }, cancelable: true })), name);

test('an unsent draft is still in the composer after a reload; a sent one is gone', async ({ page }) => {
  const errors = await start(page);
  const input = page.locator('#chatInput');
  await input.click();
  await input.fill('Entwurf vor dem Neuladen 😀');
  await page.reload();
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(input).toHaveValue('Entwurf vor dem Neuladen 😀');
  // Sending clears it for good: after the next reload the field is empty.
  await page.route(url => /\/api\/bots\/[^/]+\/messages$/.test(url.pathname), route => route.request().method() === 'POST'
    ? route.fulfill(json({ id: 999999, role: 'user', text: 'x', at: Date.now(), status: 'done' })) : route.continue());
  await input.press('Enter');
  await expect(input).toHaveValue('');
  await page.reload();
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(input).toHaveValue('');
  expect(errors).toEqual([]);
});

test('Tresor: one section per kind, an address is not under the logins and does not repeat its name', async ({ page, request }) => {
  const errors = await start(page);
  const created = [
    await (await request.post('/api/secrets', { data: { name: 'E2E Login', kind: 'login', values: { password: 'geheim-1' } } })).json(),
    await (await request.post('/api/secrets', { data: { name: 'Lieferadresse', kind: 'address', values: { street: 'Lindenweg 12' } } })).json(),
  ];
  try {
    await settings(page, 'vault');
    const content = page.locator('#settingsContent');
    const logins = content.locator('.st-section', { has: page.getByRole('heading', { name: 'Passwörter' }) });
    const addresses = content.locator('.st-section', { has: page.getByRole('heading', { name: 'Lieferadressen' }) });
    await expect(logins).toContainText('E2E Login');
    await expect(logins).not.toContainText('Lieferadresse');
    await expect(addresses).toContainText('Lieferadresse');
    // The subline is the address itself, never a word that repeats the kind.
    // Other tests may leave addresses of their own on this server: look at this entry's row only.
    await expect(addresses.locator('.st-row').filter({ has: page.getByText('Lieferadresse', { exact: true }) }).locator('small')).toHaveText(['Lindenweg 12']);
    await expect(content.getByRole('heading', { name: 'Zugangsdaten' })).toHaveCount(0);
    await page.screenshot({ path: test.info().outputPath('vault-grouped.png') });
  } finally {
    for (const entry of created) await request.delete(`/api/secrets/${entry.id}`);
  }
  expect(errors).toEqual([]);
});

test('Plugins without Composio: no search and no categories, own connections stay listed', async ({ page }) => {
  const errors = await start(page);
  await page.route(url => url.pathname === '/api/setup/composio', route => route.fulfill(json({ configured: false, keyUrl: 'https://example.com/keys', steps: [] })));
  await page.route(url => url.pathname === '/api/plugins', route => route.fulfill(json({ composioConfigured: false, categories: ['Nachrichten', 'Musik'], plugins: [
    { slug: 'mcp-eigen', name: 'Mein Server', description: '', custom: true, categories: [] },
  ] })));
  await settings(page, 'plugins');
  const content = page.locator('#settingsContent');
  await expect(content.getByText('Composio ist noch nicht eingerichtet')).toBeVisible();
  await expect(content.locator('#plSearch')).toHaveCount(0);
  await expect(content.getByRole('radiogroup', { name: 'Kategorie' })).toHaveCount(0);
  await expect(content.getByText('Mein Server')).toBeVisible();
  await page.screenshot({ path: test.info().outputPath('plugins-no-composio.png') });
  expect(errors).toEqual([]);
});

test('two windows keep each other\'s drafts, and a sent text does not come back', async ({ page, context, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const make = async name => (await (await request.post('/api/bots', { data: { name } })).json());
  const x = await make('Entwurf X'), y = await make('Entwurf Y');
  try {
    const second = await context.newPage();
    await page.goto(`/#bot=${x.id}`);
    await second.goto(`/#bot=${y.id}`);
    await expect(page.locator('#chatName')).toHaveText('Entwurf X');
    await expect(second.locator('#chatName')).toHaveText('Entwurf Y');
    await page.locator('#chatInput').fill('Text in X');
    await second.locator('#chatInput').fill('Text in Y');
    await page.reload();
    await expect(page.locator('#chatInput')).toHaveValue('Text in X');
    // The first window empties X (as a send does); the second one must not write it back.
    await page.locator('#chatInput').fill('');
    await second.locator('#chatInput').fill('Noch mehr in Y');
    await page.reload();
    await expect(page.locator('#chatName')).toHaveText('Entwurf X');
    await expect(page.locator('#chatInput')).toHaveValue('');
    await second.close();
  } finally {
    await request.delete(`/api/bots/${x.id}`);
    await request.delete(`/api/bots/${y.id}`);
  }
});

test('a deleted Orbi takes its unsent draft along', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const { id } = await (await request.post('/api/bots', { data: { name: 'Entwurf weg' } })).json();
  await page.goto(`/#bot=${id}`);
  await expect(page.locator('#chatName')).toHaveText('Entwurf weg');
  await page.locator('#chatInput').fill('Nur für diesen Chat');
  const stored = () => page.evaluate(() => JSON.stringify(localStorage));
  await expect.poll(stored).toContain('Nur für diesen Chat');
  await request.delete(`/api/bots/${id}`);
  await expect(page.locator('#chatName')).not.toHaveText('Entwurf weg');
  await expect.poll(stored).not.toContain('Nur für diesen Chat');
  await expect(page.locator('#chatInput')).not.toHaveValue('Nur für diesen Chat');
});
