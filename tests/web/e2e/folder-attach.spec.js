import { mkdirSync, mkdtempSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';

// Folders in the composer (ADR 27): the plus menu, one chip, the real tree on the server. Dropping a folder cannot be driven
// by Playwright (no webkitGetAsEntry for synthetic drops): that is a hand check in the browser and in the Mac app.
test.describe.configure({ mode: 'serial' });

const SHOTS = process.env.SHOTS || 'test-results/screens'; // not in Git

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, theme: 'dark' } });
});

async function start(page) {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(page.locator('#chatAttach')).toBeEnabled();
  return errors;
}

function makeFolder() {
  const root = join(mkdtempSync(join(tmpdir(), 'orbitbot-folder-')), 'Projekt');
  mkdirSync(join(root, 'src', 'tief'), { recursive: true });
  mkdirSync(join(root, 'node_modules', 'x'), { recursive: true });
  mkdirSync(join(root, '.git'), { recursive: true });
  writeFileSync(join(root, 'README.md'), 'hallo');
  writeFileSync(join(root, 'src', 'main.rs'), 'fn main() {}');
  writeFileSync(join(root, 'src', 'tief', 'a.txt'), 'a');
  writeFileSync(join(root, 'node_modules', 'x', 'i.js'), 'x');
  writeFileSync(join(root, '.git', 'HEAD'), 'ref');
  writeFileSync(join(root, '.env'), 'KEY=secret');
  return root;
}

test('the plus menu offers Dateien and Ordner with mouse and keyboard', async ({ page }) => {
  const errors = await start(page);
  const plus = page.locator('#chatAttach');
  await expect(plus).toHaveAttribute('aria-haspopup', 'menu');
  await plus.click();
  const menu = page.locator('.popover [role="menu"], [role="menu"]').first();
  await expect(menu.getByRole('menuitem', { name: 'Dateien hinzufügen' })).toBeVisible();
  await expect(menu.getByRole('menuitem', { name: 'Ordner hinzufügen' })).toBeVisible();
  await expect(plus).toHaveAttribute('aria-expanded', 'true');
  await expect.poll(() => page.evaluate(() => document.getAnimations().filter(a => a.playState === 'running').length)).toBe(0); // not mid-fade
  await page.screenshot({ path: `${SHOTS}/menu-dark.png` });
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menuitem', { name: 'Ordner hinzufügen' })).toHaveCount(0);
  await expect(plus).toHaveAttribute('aria-expanded', 'false');
  // Keyboard: open, arrow down, Enter on "Ordner" opens the folder picker.
  await plus.focus();
  const chooser = page.waitForEvent('filechooser');
  await page.keyboard.press('Enter');
  await expect(page.getByRole('menuitem', { name: 'Dateien hinzufügen' })).toBeVisible();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  expect((await chooser).isMultiple()).toBe(true);
  expect(errors).toEqual([]);
});

test('Ordner: one chip, one attachment, the real tree on the server', async ({ page, request }) => {
  const errors = await start(page);
  await page.locator('#chatAttach').click();
  const chooser = page.waitForEvent('filechooser');
  await page.getByRole('menuitem', { name: 'Ordner hinzufügen' }).click();
  await (await chooser).setFiles(makeFolder());
  const chips = page.locator('#chatAttachments .chat-attachment');
  await expect(chips).toHaveCount(1);
  await expect(chips.first().locator('.chat-attachment__name')).toHaveText('Projekt');
  await expect(chips.first().locator('.chat-attachment__size')).toHaveText(/^3 Dateien · \d+ B$/);
  await expect(page.locator('#chatAttachments .chat-attachment[data-pending]')).toHaveCount(0, { timeout: 20_000 });
  await page.screenshot({ path: `${SHOTS}/composer-chip-dark.png` });
  await page.locator('#chatInput').fill('Schau in den Ordner');
  await page.locator('#chatSend').click();
  const card = page.locator('#chatColumn .chat-doc', { hasText: 'Projekt' }).last();
  await expect(card).toBeVisible();
  await expect(card.locator('small')).toHaveText(/^3 Dateien · \d+ B$/);
  expect(await card.evaluate(element => element.tagName)).toBe('DIV'); // no link: a folder has no download
  await page.screenshot({ path: `${SHOTS}/message-chip-dark.png` });
  // The server holds one folder attachment of three files.
  const bots = await (await request.get('/api/bots')).json();
  const files = await (await request.get(`/api/bots/${bots[0].id}/attachments`)).json();
  const folder = files.find(file => file.name === 'Projekt' && file.mediaType === 'inode/directory');
  expect(folder).toMatchObject({ files: 3 });
  expect(errors).toEqual([]);
});

test('Ordner: removing the chip while it uploads cancels it; Dateien still works', async ({ page }) => {
  await start(page);
  let cancelled = 0;
  await page.route('**/api/bots/*/folders/*/files?**', async route => { await new Promise(resolve => setTimeout(resolve, 800)); await route.continue(); });
  await page.route('**/api/bots/*/folders/*', async route => { if (route.request().method() === 'DELETE') cancelled += 1; await route.continue(); });
  await page.locator('#chatAttach').click();
  const chooser = page.waitForEvent('filechooser');
  await page.getByRole('menuitem', { name: 'Ordner hinzufügen' }).click();
  await (await chooser).setFiles(makeFolder());
  await expect(page.locator('#chatAttachments .chat-attachment[data-pending]')).toHaveCount(1);
  await page.locator('#chatAttachments [data-remove-file]').click();
  await expect(page.locator('#chatAttachments .chat-attachment')).toHaveCount(0);
  await expect.poll(() => cancelled).toBeGreaterThan(0);
  // A plain file still goes through the "Dateien" entry.
  await page.locator('#chatFile').setInputFiles({ name: 'a.txt', mimeType: 'text/plain', buffer: Buffer.from('abc') });
  await expect(page.locator('#chatAttachments .chat-attachment')).toHaveCount(1);
  await expect(page.locator('#chatAttachments .chat-attachment[data-pending]')).toHaveCount(0, { timeout: 10_000 });
});

test('Ordner: a folder with nothing to send shows a clear German message', async ({ page }) => {
  await start(page);
  const root = join(mkdtempSync(join(tmpdir(), 'orbitbot-folder-')), 'Nur-Muell');
  mkdirSync(join(root, 'node_modules', 'x'), { recursive: true }); // not hidden: every browser lists it
  writeFileSync(join(root, 'node_modules', 'x', 'i.js'), 'x');
  writeFileSync(join(root, 'Thumbs.db'), 'x');
  symlinkSync('/etc/hosts', join(root, 'link'));
  await page.locator('#chatAttach').click();
  const chooser = page.waitForEvent('filechooser');
  await page.getByRole('menuitem', { name: 'Ordner hinzufügen' }).click();
  await (await chooser).setFiles(root);
  await expect(page.getByText('Im Ordner „Nur-Muell“ ist keine Datei, die gesendet werden kann.')).toBeVisible();
  await expect(page.locator('#chatAttachments .chat-attachment')).toHaveCount(0);
});

test('Ordner: removing the chip while the upload is still opening still cancels it on the server', async ({ page }) => {
  await start(page);
  let opened = 0, cancelled = 0;
  await page.route('**/api/bots/*/folders?**', async route => { opened += 1; await new Promise(resolve => setTimeout(resolve, 800)); await route.continue(); });
  await page.route('**/api/bots/*/folders/*', async route => { if (route.request().method() === 'DELETE') cancelled += 1; await route.continue(); });
  await page.locator('#chatAttach').click();
  const chooser = page.waitForEvent('filechooser');
  await page.getByRole('menuitem', { name: 'Ordner hinzufügen' }).click();
  await (await chooser).setFiles(makeFolder());
  await expect.poll(() => opened).toBe(1);
  await page.locator('#chatAttachments [data-remove-file]').click(); // the answer of the server is not there yet
  await expect.poll(() => cancelled).toBe(1);
});

test('Ordner: removing the chip while the server finishes the folder deletes the finished attachment', async ({ page, request }) => {
  await start(page);
  let finished = '', deleted = '';
  await page.route('**/api/bots/*/folders/*/done', async route => {
    const response = await route.fetch(); // the server is done at once; the answer reaches the page late
    finished = (await response.json()).id;
    await new Promise(resolve => setTimeout(resolve, 1200));
    await route.fulfill({ response });
  });
  await page.route('**/api/attachments/*', async route => { if (route.request().method() === 'DELETE') deleted = route.request().url().split('/').pop(); await route.continue(); });
  await page.locator('#chatAttach').click();
  const chooser = page.waitForEvent('filechooser');
  await page.getByRole('menuitem', { name: 'Ordner hinzufügen' }).click();
  await (await chooser).setFiles(makeFolder());
  await expect(page.locator('#chatAttachments .chat-attachment__size')).toContainText(/\d+ von 3 Dateien|3 von 3/, { timeout: 10_000 });
  await page.screenshot({ path: `${SHOTS}/progress-dark.png` });
  await page.locator('#chatAttachments [data-remove-file]').click(); // the server is just finishing: `done` cannot be stopped
  await expect.poll(() => deleted, { timeout: 10_000 }).not.toBe('');
  expect(deleted).toBe(finished);
  await expect(page.locator('#chatAttachments .chat-attachment')).toHaveCount(0);
  const bots = await (await request.get('/api/bots')).json();
  const list = await (await request.get(`/api/bots/${bots[0].id}/attachments`)).json();
  expect(list.some(file => file.id === finished)).toBe(false);
});

test('a picked picture shows as a thumbnail in the composer (blob: pictures pass the CSP)', async ({ page }) => {
  const errors = await start(page);
  await page.locator('#chatAttach').click();
  const chooser = page.waitForEvent('filechooser');
  await page.getByRole('menuitem', { name: 'Dateien hinzufügen' }).click();
  const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==', 'base64');
  await (await chooser).setFiles({ name: 'bild.png', mimeType: 'image/png', buffer: png });
  const image = page.locator('#chatAttachments img').first();
  await expect(image).toBeVisible();
  await expect.poll(() => image.evaluate(img => img.complete && img.naturalWidth)).toBeGreaterThan(0);
  expect(errors).toEqual([]);
});

test('the preview window leafs through files only: a folder in the same message is skipped', async ({ page }) => {
  const errors = await start(page);
  const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==', 'base64');
  await page.locator('#chatAttach').click();
  let chooser = page.waitForEvent('filechooser');
  await page.getByRole('menuitem', { name: 'Dateien hinzufügen' }).click();
  await (await chooser).setFiles({ name: 'nur-bild.png', mimeType: 'image/png', buffer: png });
  await expect(page.getByRole('menuitem', { name: 'Ordner hinzufügen' })).toHaveCount(0); // the first menu has finished fading out
  await page.locator('#chatAttach').click();
  chooser = page.waitForEvent('filechooser');
  await page.getByRole('menuitem', { name: 'Ordner hinzufügen' }).click();
  await (await chooser).setFiles(makeFolder());
  await expect(page.locator('#chatAttachments .chat-attachment[data-pending]')).toHaveCount(0, { timeout: 20_000 });
  await page.locator('#chatInput').fill('Bild und Ordner');
  await page.locator('#chatSend').click();
  const media = page.locator('#chatColumn .chat-media[aria-label^="nur-bild.png"]').last();
  await expect(media).toBeVisible();
  await media.click();
  const dialog = page.locator('.fp-dialog');
  await expect(dialog.locator('h2')).toHaveText('nur-bild.png');
  await expect(dialog.locator('[data-fp-count]')).toHaveCount(0); // one file, so no pager
  await page.keyboard.press('ArrowRight');
  await expect(dialog.locator('h2')).toHaveText('nur-bild.png');
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  expect(errors).toEqual([]);
});
