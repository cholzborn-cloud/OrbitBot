import { expect, test } from '@playwright/test';
import { openRoutines, pasteText } from './helpers.js';

// Nutzertest step 8: a field with maxlength never cuts text without a word (core/ui.js limitNote). Here the fields that
// already have their own hint or error line: the note stands beside that line, and neither takes the other's text.
// Also a real paste through the clipboard, and the url field of an own MCP server (an email field: tests/web/unit/field-limit.test.js).
test.describe.configure({ mode: 'serial' });

const NOTE = max => `Höchstens ${max} Zeichen, der Rest wurde nicht übernommen.`;
const json = (body, status = 200) => ({ status, contentType: 'application/json', body: JSON.stringify(body) });

test.beforeEach(async ({ request, page }) => {
  await request.put('/api/settings', { data: { setupDone: true, name: 'Test' } });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
});

test('routine editor: a pasted text past 10,000 characters shows the note, and the error keeps its own line', async ({ page, context, browserName }) => {
  test.skip(browserName !== 'chromium', 'the clipboard permissions are Chromium only');
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  const bot = (await (await page.request.get('/api/bots')).json())[0];
  for (const routine of await (await page.request.get(`/api/bots/${bot.id}/routines`)).json()) await page.request.delete(`/api/routines/${routine.id}`);
  const made = await (await page.request.post(`/api/bots/${bot.id}/routines`, { data: { name: 'Zähne', instruction: 'Zähne putzen.', cron: '0 8 * * *' } })).json();
  await openRoutines(page);
  const row = page.locator(`#rtAll [data-routine="${made.id}"]`);
  await row.locator('.rt-row-text').click();
  await row.getByRole('button', { name: 'Ändern' }).click();
  const what = page.locator('#rtWhat'), field = page.locator('#rtWhatField');
  await what.clear();
  await page.locator('#rtSave').click();
  const line = field.locator('> small:not(.fld-limit)');
  await expect(line).toHaveText('Schreib auf, was passieren soll.');
  // A real paste: the text goes through the clipboard and the browser cuts it at maxlength.
  await page.evaluate(text => navigator.clipboard.writeText(text), 'Lies vor. '.repeat(1005));
  await what.focus();
  await page.keyboard.press('ControlOrMeta+V');
  await expect.poll(() => what.evaluate(el => el.value.length)).toBe(10000);
  await expect(field.locator('> small.fld-limit')).toHaveText(NOTE(10000));
  await expect(field.locator('> small.fld-limit')).toBeVisible();
  await expect(line).toHaveText(''); // the input cleared the error in its own line, not the note
  await expect(field).not.toHaveClass(/\berror\b/);
  await page.screenshot({ path: test.info().outputPath('routine-what-limit.png') });
  await page.keyboard.press('Escape');
  await page.request.delete(`/api/routines/${made.id}`);
});

// The kind rows the vault tests start from show on an empty vault only; earlier files leave entries on the shared server.
const emptyVault = (page, post) => page.route('**/api/secrets', route => {
  if (route.request().method() === 'GET') return route.fulfill(json([]));
  return post ? route.fulfill(post) : route.continue();
});

test('vault: a label past 100 characters shows the note; the hint stays, and a taken name lands in the hint line', async ({ page }) => {
  await emptyVault(page, json({ error: 'name taken', code: 'name_taken' }, 409));
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'vault' }, cancelable: true })));
  await page.locator('#settingsContent [data-vault-new="note"]').click();
  const name = page.locator('#vaultName'), field = page.locator('#vault [data-fld="label"]');
  const hint = field.locator('> small:not(.fld-limit)'), note = field.locator('> small.fld-limit');
  const hintText = await hint.textContent();
  await name.focus();
  await pasteText(page, 'Notiz'.padEnd(120, 'x'));
  await expect(name).toHaveValue('Notiz'.padEnd(100, 'x'));
  await expect(note).toHaveText(NOTE(100));
  await expect(hint).toHaveText(hintText);
  await page.locator('#vault [data-vf]').first().fill('Etwas Geheimes');
  await page.locator('#vault').getByRole('button', { name: 'Speichern', exact: true }).click(); // the kind's picker also says "speichern"
  await expect(field).toHaveClass(/\berror\b/);
  await expect(hint).not.toHaveText(hintText); // the reason sits in the hint line
  await expect(hint).not.toHaveText('');
  await expect(note).toHaveText(NOTE(100)); // and the note keeps its own text
  await page.screenshot({ path: test.info().outputPath('vault-name-limit.png') });
  await page.keyboard.press('Escape');
});

// Text that reaches the field without a paste (an input method, the emoji picker): a field that is full, and an emoji that needs
// two slots with one left. WebKit drops both before beforeinput and sends no text with it (core/ui.js).
test('vault: text that does not fit at all shows the note too, also without a paste', async ({ page }) => {
  await emptyVault(page);
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'vault' }, cancelable: true })));
  await page.locator('#settingsContent [data-vault-new="note"]').click();
  const name = page.locator('#vaultName'), note = page.locator('#vault [data-fld="label"] > small.fld-limit');
  await name.fill('x'.repeat(100));
  await name.focus();
  await page.keyboard.insertText('y');
  await expect(name).toHaveValue('x'.repeat(100));
  await expect(note).toHaveText(NOTE(100));
  await name.fill('x'.repeat(99));
  await expect(note).toHaveCount(0);
  await name.focus();
  await page.keyboard.insertText('😀');
  await expect(name).toHaveValue('x'.repeat(99));
  await expect(note).toHaveText(NOTE(100));
  await page.keyboard.press('Escape');
});

test('the url field of an own MCP server also says when it cut a pasted address', async ({ page }) => {
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'providers', anchor: 'plugins' }, cancelable: true })));
  await page.getByRole('button', { name: 'Eigenen MCP-Server hinzufügen' }).click();
  const url = page.locator('#pvServerUrl');
  await url.focus();
  await pasteText(page, `https://example.com/${'a'.repeat(2100)}`);
  await expect.poll(() => url.evaluate(el => el.value.length)).toBe(2000);
  const note = url.locator('xpath=..').locator('> small.fld-limit');
  await expect(note).toHaveText(NOTE(2000));
  await page.keyboard.press('Backspace');
  await expect(note).toHaveCount(0);
  await url.fill('');
  await url.focus();
  await page.keyboard.insertText('https://example.com/mcp'); // fits: no note
  await expect(url).toHaveValue('https://example.com/mcp');
  await expect(note).toHaveCount(0);
  await page.keyboard.press('Escape');
});
