import { expect, test } from '@playwright/test';
import { chooseOption } from './helpers.js';

// Small findings around the settings and deleting an Orbi (Chromium and WebKit, against the real orbitbotd).

test.beforeEach(async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true, name: 'Test' } });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
});
test.afterEach(({ page }) => page.unrouteAll({ behavior: 'ignoreErrors' }));

const settings = (page, name) => page.evaluate(target => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: target }, cancelable: true })), name);

test('deleting the only Orbi does not send the user to pick another coordinator', async ({ page }) => {
  const ask = count => page.evaluate(async keep => {
    const { store } = await import('/assets/core/app.js');
    const { deleteTarget } = await import('/assets/orbis.js');
    const [first] = store.get().bots;
    const bots = [{ ...first, primary: true }, { ...first, id: 'zweiter', name: 'Zweiter', primary: false }];
    store.set({ bots: bots.slice(0, keep) });
    deleteTarget('bot', first.id);
  }, count);
  await ask(1);
  const dialog = page.getByRole('alertdialog').or(page.getByRole('dialog'));
  await expect(dialog).toContainText('nicht rückgängig');
  await expect(dialog).not.toContainText('Koordinator');
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await ask(2);
  await expect(dialog).toContainText('Danach hast du keinen Koordinator');
});

test('a skill keeps its name as typed; one without a title reads as before', async ({ page, request }) => {
  const typed = 'Prüfung für Ärzte: Überblick & Zusammenfassung';
  const slug = 'pruefung-fuer-aerzte-ueberblick-zusammen';
  await request.delete(`/api/skills/${slug}`);
  await request.post('/api/skills', { data: { name: 'alt-ohne-titel', description: 'Alt', body: 'x' } });
  await settings(page, 'skills');
  await expect(page.locator('[data-skill="alt-ohne-titel"] b')).toHaveText('Alt ohne titel');
  await page.locator('[data-action="skill-add"]').first().click();
  await page.locator('#skillName').fill('🎉 !');
  await page.locator('#skillDescription').fill('Wofür');
  await page.locator('#skillBody').fill('Wie');
  await page.locator('#skillSave').click();
  await expect(page.locator('#skillError')).toHaveText('Der Name braucht mindestens einen Buchstaben oder eine Zahl.');
  await page.locator('#skillName').fill(typed);
  await page.locator('#skillSave').click();
  await expect(page.locator(`[data-skill="${slug}"] b`)).toHaveText(typed);
  // A save without a title (botctl, a lesson) keeps it.
  await request.post('/api/skills', { data: { name: slug, description: 'Neu', body: 'neu' } });
  expect((await (await request.get(`/api/skills/${slug}`)).json()).title).toBe(typed);
  await page.locator(`[data-skill="${slug}"]`).click();
  await expect(page.locator('#skillName')).toHaveValue(typed);
  await page.locator('#skillDelete').click();
  await expect(page.getByText(`Skill „${typed}“ löschen?`)).toBeVisible();
  await page.keyboard.press('Escape');
  await request.delete(`/api/skills/${slug}`);
  await request.delete('/api/skills/alt-ohne-titel');
});

test('the vault refuses a website and an authenticator key that cannot work', async ({ page, request }) => {
  await settings(page, 'vault');
  await page.locator('[data-action="open-vault"]').first().click();
  await page.locator('#vaultName').fill('Login Prüfung');
  await page.locator('[data-vf="url"]').fill('das ist keine adresse');
  await page.locator('[data-vf="username"]').fill('test');
  await page.locator('[data-vf="password"]').fill('nur-ein-testwert');
  await page.locator('[data-vf="totp"]').fill('!!!abc');
  await page.locator('#vaultSave').click();
  await expect(page.locator('#vault [data-fld="url"]')).toContainText('Die Website-Adresse stimmt nicht');
  await expect(page.locator('#vault [data-fld="totp"]')).toContainText('Der Authenticator-Schlüssel stimmt nicht');
  const refused = await request.post('/api/secrets', { data: { name: 'Direkt', kind: 'login', values: { url: 'kein host', password: 'nur-ein-testwert' } } });
  expect([refused.status(), (await refused.json()).code]).toEqual([400, 'vault_url_invalid']);
  await page.locator('[data-vf="url"]').fill('beispiel.de');
  await page.locator('[data-vf="totp"]').fill('JBSWY3DPEHPK3PXP');
  await page.locator('#vaultSave').click();
  await expect(page.locator('#vault')).toHaveCount(0);
  const entry = (await (await request.get('/api/secrets')).json()).find(item => item.name === 'Login Prüfung');
  await request.delete(`/api/secrets/${entry.id}`);
});

test('the vault form: the label message leaves with its kind, a card hint names only the number', async ({ page, request }) => {
  await settings(page, 'vault');
  await page.locator('[data-action="open-vault"]').first().click();
  await page.locator('#vaultSave').click();
  await expect(page.locator('#vault [data-fld="label"]')).toContainText('Schulportal');
  await chooseOption(page, '#vaultKind', 'payment_card');
  await expect(page.locator('#vault [data-fld="label"]')).not.toContainText('Schulportal');
  await expect(page.locator('#vaultName')).toHaveAttribute('aria-invalid', 'false');
  await page.keyboard.press('Escape');
  await expect(page.locator('#vault')).toHaveCount(0);
  const card = await (await request.post('/api/secrets', { data: { name: 'Testkarte', kind: 'payment_card', values: { number: '4242424242424242', holder: 'Test', expiry: '08/39' } } })).json();
  await page.reload();
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await settings(page, 'vault');
  await page.locator(`[data-vault-edit="${card.id}"]`).click();
  await expect(page.locator('#vaultHint')).toContainText('Lässt du die Kartennummer leer, bleibt sie erhalten.');
  await expect(page.locator('#vaultHint')).not.toContainText('Prüfnummer');
  await request.delete(`/api/secrets/${card.id}`);
});

test('plugins without a connection say it once, and one retry brings everything back', async ({ page }) => {
  await page.route(/\/api\/(plugins|setup\/composio|mcp)/, route => route.abort());
  await settings(page, 'plugins');
  const content = page.locator('#settingsContent');
  await expect(content.locator('.pl-body .st-error')).toBeVisible();
  await expect(content.locator('.pv-failed')).toHaveCount(1);
  await expect(content.getByRole('button', { name: 'Erneut versuchen' })).toHaveCount(1);
  await page.unrouteAll({ behavior: 'ignoreErrors' });
  await content.getByRole('button', { name: 'Erneut versuchen' }).click();
  await expect(content.locator('[data-anchor="composio"] .pv-service')).toBeVisible();
});

test('a dictation install that fails says so', async ({ page }) => {
  await page.route('**/api/speech/install', route => route.fulfill({ status: 400, json: { error: 'Die Installation hat nicht geklappt (os error 2). Versuch es gleich nochmal.', code: 'bad_request' } }));
  await settings(page, 'workspace');
  await page.locator('[data-action="install-speech"]').click();
  await expect(page.getByText('Die Installation hat nicht geklappt. Versuch es gleich noch einmal.')).toBeVisible();
  await expect(page.getByText('Schau kurz drüber')).toHaveCount(0);
});

test('a dictation install without room on the server says how much it needs', async ({ page }) => {
  await page.route('**/api/speech/install', route => route.fulfill({ status: 400, json: { error: 'Für Diktieren ist nicht genug Platz auf dem Server. Es braucht 6 GB.', code: 'bad_request' } }));
  await settings(page, 'workspace');
  await page.locator('[data-action="install-speech"]').click();
  await expect(page.getByText('Für Diktieren ist nicht genug Platz auf dem Server. Es braucht 6 GB.')).toBeVisible();
});

test('390 px: the reset sentence has room and the window bar covers no setting', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await settings(page, 'general');
  const text = page.locator('#settingsContent [data-anchor="reset"] .st-text');
  // The page draws itself again while it loads: a box asked for in that moment is null, so ask again.
  await expect.poll(async () => (await text.boundingBox())?.width ?? 0).toBeGreaterThanOrEqual(220);
  const bar = await page.locator('.window-bar').boundingBox();
  const scroll = await page.locator('.st-scroll').boundingBox();
  expect(scroll.y).toBeGreaterThanOrEqual(bar.y + bar.height);
  // A notice with a button keeps readable lines.
  await page.route(/\/api\/(plugins|setup\/composio|mcp)/, route => route.abort());
  await settings(page, 'plugins');
  const words = page.locator('#settingsContent .pl-body .st-error > span');
  await expect(words).toBeVisible();
  await expect.poll(async () => (await words.boundingBox())?.width ?? 0).toBeGreaterThanOrEqual(180);
});
