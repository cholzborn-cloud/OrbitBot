import { readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';
import { shot } from './helpers/shots.js';

const fixture = name => readFileSync(new URL(`../fixtures/media/${name}`, import.meta.url));
const file = (id, name, mediaType, size, day) => ({ id, name, mediaType, size, createdAt: `2026-01-0${day}T12:00:00Z` });
const long = `${'Überblick'.repeat(12)}.md`;
const files = [
  file('notes', long, 'text/markdown', 90000000, 3),
  file('zip', 'Backup.zip', 'application/zip', 5100, 1),
  file('pic', 'Abend.png', 'image/png', 3400, 4),
  file('site', 'Orbit.url', 'text/uri-list', 120, 2),
];

test.beforeEach(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, language: 'de', sidebar: { panelWidth: 300 } } });
});

async function openFiles(page, list) {
  const [bot] = await (await page.request.get('/api/bots')).json();
  if (list) await page.route(`**/api/bots/${bot.id}/attachments`, route => route.fulfill({ json: list }));
  if (page.url().endsWith(`#bot=${bot.id}`)) await page.reload();
  else await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.locator('#pill').click();
  await page.getByRole('tab', { name: 'Bibliothek' }).click();
  return page.locator('#orbFiles');
}

async function choose(page, submenu, name) {
  await page.locator('#orbFileFilter').click();
  await page.getByRole('menuitem', { name: submenu }).click();
  await page.getByRole('menuitemradio', { name, exact: true }).click();
  await expect(page.locator('.context-menu__popover')).toHaveCount(0);
}

test('sorting and filters stay on this device and control the shared preview', async ({ page }) => {
  const ranges = [], unexpected = [];
  await page.route('**/api/attachments/*', route => {
    const id = route.request().url().split('/').pop();
    if (id === 'notes') {
      ranges.push(route.request().headers().range);
      return route.fulfill({ body: '# Budget\n\n[Plan](https://example.org/)\n\n<script>bad()</script>' });
    }
    if (id === 'site') return route.fulfill({ body: '[InternetShortcut]\nURL=https://example.org/projects' });
    if (id === 'pic') return route.fulfill({ contentType: 'image/png', body: fixture('bild.png') });
    unexpected.push(id);
    return route.abort();
  });
  const root = await openFiles(page, files);
  const order = (...ids) => expect.poll(() => root.locator('[data-file-open]').evaluateAll(nodes => nodes.map(node => node.dataset.fileOpen))).toEqual(ids);
  await order('pic', 'notes', 'site', 'zip');
  await expect(root.locator('.fp-paper h1')).toHaveText('Budget');
  await expect(root.locator('.fp-site')).toHaveCount(1);
  await expect(root.locator('script, a, [tabindex]')).toHaveCount(0);
  await expect(root.locator('[data-file-open="notes"]')).toHaveAttribute('title', new RegExp(`^${long}\n85,8 MB · 3\\. Jan`));
  expect(await root.locator('[data-file-open="notes"] .oo-file-name').evaluate(span => span.scrollWidth > span.clientWidth)).toBe(true);
  expect(await page.locator('[data-p="bibliothek"]').evaluate(panel => panel.scrollWidth <= panel.clientWidth + 1)).toBe(true);
  expect(ranges.every(range => range === 'bytes=0-4095')).toBe(true);
  await choose(page, 'Sortieren nach', 'Name');
  await order('pic', 'zip', 'site', 'notes');
  await expect(root.locator('h4')).toHaveCount(0); // one card: days make no sense by name
  await expect(root.locator('.oo-card')).toHaveCount(1);
  await choose(page, 'Reihenfolge', 'Z bis A');
  await order('notes', 'site', 'zip', 'pic');
  await choose(page, 'Sortieren nach', 'Art');
  await order('notes', 'pic', 'site', 'zip');
  await choose(page, 'Sortieren nach', 'Größe');
  await order('notes', 'zip', 'pic', 'site');
  await choose(page, 'Reihenfolge', 'Kleinste zuerst');
  await order('site', 'pic', 'zip', 'notes');
  await openFiles(page);
  await order('site', 'pic', 'zip', 'notes');
  await choose(page, 'Filter hinzufügen', 'Dokumente');
  await order('zip', 'notes');
  await expect(page.locator('#orbFileFilter')).toHaveAttribute('data-active', '');
  await root.locator('[data-file-open="notes"]').press('Enter');
  await expect(page.locator('.fp-dialog .fp-markdown h1')).toHaveText('Budget');
  await page.keyboard.press('ArrowLeft');
  await expect(page.locator('.fp-dialog h2')).toHaveAttribute('title', 'Backup.zip');
  await expect(page.locator('[data-fp-count]')).toHaveText('1 / 2');
  await page.keyboard.press('Escape');
  await openFiles(page); // the filter survives a reload, and says so
  await order('zip', 'notes');
  await page.getByRole('button', { name: 'Filter „Dokumente“ entfernen' }).click();
  await expect(page.locator('#orbFileChips')).toBeHidden();
  await choose(page, 'Filter hinzufügen', 'Links');
  await order('site');
  await root.locator('[data-file-open="site"]').click();
  await expect(page.locator('.fp-dialog a[target="_blank"]')).toHaveAttribute('href', 'https://example.org/projects');
  await page.keyboard.press('Escape');
  await choose(page, 'Filter hinzufügen', 'Links'); // the chosen one again removes it
  await order('site', 'pic', 'zip', 'notes');
  expect(unexpected).toEqual([]);
});

test('loading, retry, native Office thumbnail, broken image and oversized media fallbacks', async ({ page }) => {
  const requested = [];
  await page.addInitScript(png => {
    window.__thumbs = [];
    window.__TAURI__ = { core: { invoke: async (command, args) => {
      if (command !== 'file_thumbnail') return null;
      window.__thumbs.push(args.id);
      return Uint8Array.from(atob(png), ch => ch.charCodeAt(0)).buffer;
    } } };
  }, fixture('bild.png').toString('base64'));
  const list = [file('big', 'Long.mov', 'video/quicktime', 90000000, 4), file('bad', 'broken.png', 'image/png', 400, 2), file('word', 'Text.docx', 'application/msword', 400, 3), file('folder', 'Archive', 'inode/directory', 500, 1)];
  let release, failed = true;
  const waiting = new Promise(resolve => { release = resolve; });
  await page.route('**/api/bots/*/attachments', async route => {
    if (!failed) return route.fulfill({ json: list });
    await waiting;
    return route.fulfill({ status: 404, json: {} });
  });
  await page.route('**/api/attachments/*', route => { requested.push(route.request().url().split('/').pop()); return route.fulfill({ status: 404 }); });
  const root = await openFiles(page);
  await expect(root).toHaveAttribute('aria-busy', 'true');
  release();
  await expect(root.getByRole('alert')).toBeVisible();
  failed = false;
  await root.getByRole('button', { name: 'Erneut versuchen' }).click();
  await expect(root.locator('[data-thumbnail="word"] img')).toHaveAttribute('src', /^data:image\/png/);
  await expect(root.locator('[data-thumbnail="big"] i')).toHaveText('MOV');
  await expect(root.locator('[data-file-open="folder"]')).toHaveCount(0);
  await expect.poll(() => requested).toContain('bad');
  await expect(root.locator('[data-thumbnail="bad"] i')).toHaveText('PNG');
  expect(requested).not.toContain('big');
  expect(await page.evaluate(() => window.__thumbs)).toEqual(['word']);
  await choose(page, 'Filter hinzufügen', 'Links');
  await expect(root.locator('.oo-empty')).toContainText('Keine Dateien');
  await root.getByRole('button', { name: 'Filter entfernen' }).click();
  await expect(root.locator('.oo-file')).toHaveCount(4);
  await root.locator('[data-file-id="folder"]').click(); // no preview for a folder: its menu
  await expect(page.getByRole('menuitem', { name: 'Löschen' })).toBeVisible();
  await expect(page.getByRole('menuitem', { name: 'Öffnen' })).toHaveCount(0);
});

test('real attachment bytes yield an image, video frame, waveform, PDF and table', async ({ page, request }) => {
  const [bot] = await (await request.get('/api/bots')).json();
  const ids = [];
  try {
    for (const [name, type] of [['clip.mp4', 'video/mp4'], ['ton.m4a', 'audio/mp4'], ['bild.png', 'image/png'], ['bericht.pdf', 'application/pdf'], ['noten.csv', 'text/csv']]) {
      const response = await request.post(`/api/bots/${bot.id}/attachments?name=${name}`, { data: fixture(name), headers: { 'Content-Type': type } });
      expect(response.ok()).toBe(true);
      ids.push((await response.json()).id);
    }
    const root = await openFiles(page);
    await expect(root.locator('[data-type="image"] img').first()).toBeVisible();
    await expect(root.locator('.fp-paper td').first()).toBeVisible();
    await expect(root.locator('canvas').first()).toHaveJSProperty('width', 320);
    await expect(root.locator('.fp-wave rect')).toHaveCount(48);
    const pdf = root.locator(`[data-thumbnail="${ids[3]}"]`);
    // No viewer frame as a thumbnail in the browser (it reloads on every render): the type icon stays.
    await expect(pdf.locator('i')).toHaveText('PDF');
    await expect(pdf.locator('iframe')).toHaveCount(0);
    await page.locator('.right').screenshot({ path: test.info().outputPath('media.png'), animations: 'disabled' });
    await root.locator(`[data-file-open="${ids[3]}"]`).click();
    await expect(page.locator('.fp-dialog .fp-frame')).toHaveAttribute('src', `/api/attachments/${ids[3]}`);
  } finally { for (const id of ids) await request.delete(`/api/attachments/${id}`); }
});

test('a file uploaded while the Files panel stays open appears there without reopening it', async ({ page, request }) => {
  const [bot] = await (await request.get('/api/bots')).json();
  const root = await openFiles(page);
  await expect(root).not.toHaveAttribute('aria-busy', 'true');
  const name = `Neu-${Date.now()}.csv`;
  // The upload event names its Orbi inside the attachment ({type:'attachment', attachment:{botId}}).
  const response = await request.post(`/api/bots/${bot.id}/attachments?name=${name}`, { data: fixture('noten.csv'), headers: { 'Content-Type': 'text/csv' } });
  expect(response.ok()).toBe(true);
  const { id } = await response.json();
  try {
    await expect(root.locator(`[data-file-open="${id}"]`)).toBeVisible();
    await expect(root.locator(`[data-file-open="${id}"]`)).toHaveAttribute('title', new RegExp(`^${name}\n`));
    await shot(page, 'files-upload-open-panel', { locator: page.locator('.right') });
  } finally { await request.delete(`/api/attachments/${id}`); }
  await expect(root.locator(`[data-file-open="${id}"]`)).toHaveCount(0); // a deletion (botId at the top) keeps working
});
