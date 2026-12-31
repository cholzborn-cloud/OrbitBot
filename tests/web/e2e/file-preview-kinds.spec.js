import { expect, test } from '@playwright/test';

// The preview window for every kind of file (package vorschau-oeffnen-mit): picture, PDF, Markdown, CSV, JSON, HTML and
// an office file in one message; arrow keys leaf through them, Escape closes. The Mac app's "Öffnen mit" is checked with a
// faked window.__TAURI__. With SHOTS_DIR set the spec also saves screenshots (light and dark).
const SHOTS = process.env.SHOTS_DIR;
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==', 'base64');
const CSV = 'name,city\n"Müller, Anna",Köln\nBob,"Ber\nlin"\n';
const FILES = [
  { id: 'fp-png', name: 'bild.png', mediaType: 'image/png', size: PNG.length, body: PNG },
  { id: 'fp-pdf', name: 'vertrag.pdf', mediaType: 'application/pdf', size: 800, body: '%PDF-1.4' },
  { id: 'fp-md', name: 'notiz.md', mediaType: 'text/markdown', size: 200, body: '# Hallo Welt\n\n- eins\n- zwei\n\n<script>window.__pwn = 1</script>\n\n<img src=x onerror="window.__pwn = 2">' },
  { id: 'fp-csv', name: 'tabelle.csv', mediaType: 'text/csv', size: CSV.length, body: CSV },
  { id: 'fp-json', name: 'daten.json', mediaType: 'application/json', size: 20, body: '{"a":[1,2],"b":{"c":true}}' },
  { id: 'fp-html', name: 'seite.html', mediaType: 'text/html', size: 60, body: '<h1>Seite</h1><script>window.__pwn = 3</script>' },
  { id: 'fp-docx', name: 'bericht.docx', mediaType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document', size: 9000, body: 'PK' },
];

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  if (!bots.some(bot => bot.name === 'Orbi')) await request.post('/api/bots', { data: { name: 'Orbi' } });
});

async function open(page, { native } = {}) {
  const me = (await (await page.request.get('/api/bots')).json()).find(bot => bot.name === 'Orbi');
  const now = Date.now();
  const messages = [
    { id: 1, botId: me.id, role: 'user', text: 'Schick mir alles.', at: now - 4 * 60000, status: 'done' },
    { id: 2, botId: me.id, role: 'bot', text: 'Hier sind die Dateien.', attachments: FILES.map(({ body, ...file }) => file), at: now - 3 * 60000, status: 'done' },
  ];
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
  if (native) await page.addInitScript(native);
  await page.route(url => url.pathname === `/api/bots/${me.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue());
  for (const file of FILES) await page.route(`**/api/attachments/${file.id}`, route => route.fulfill({ status: 200, contentType: file.mediaType, body: file.body }));
  // The server puts its small script in front of the page. This one answers the window like it: a silent page is started again after 5 s and then stopped.
  const answers = `<script>const c=new MessageChannel();c.port1.onmessage=()=>c.port1.postMessage('here');parent.postMessage('orbitbot-preview','*',[c.port2])</script>`;
  await page.route('**/api/attachments/fp-html/preview', route => route.fulfill({ status: 200, contentType: 'text/html', body: answers + FILES.find(file => file.id === 'fp-html').body }));
  await page.goto('/');
  await expect(page.locator('#chatColumn .chat-entry').first()).toBeVisible();
}

for (const theme of ['light', 'dark']) {
  test(`every kind opens in one window, arrows leaf through, Escape closes, nothing runs (${theme})`, async ({ page, request }) => {
    await request.put('/api/settings', { data: { theme } });
    try {
      const errors = [];
      // The browser puts a size change off to the next frame; WebKit reports that as an error, nothing fails.
      page.on('pageerror', error => { if (!/^ResizeObserver loop/.test(error.message)) errors.push(error.message); });
      await page.emulateMedia({ colorScheme: theme });
      await open(page);
      if (SHOTS) await page.screenshot({ path: `${SHOTS}/cards-${theme}.png` });
      const dialog = page.locator('.fp-dialog');
      await page.locator('.chat-media[data-preview="fp-png"]').click();
      await expect(dialog).toBeVisible();
      await expect(dialog.locator('.chat-preview img')).toHaveAttribute('src', '/api/attachments/fp-png');
      await expect(dialog.locator('[data-fp-count]')).toHaveText('1 / 7');
      if (SHOTS) { await page.waitForTimeout(400); await page.screenshot({ path: `${SHOTS}/image-${theme}.png` }); }
      const next = async () => { await page.keyboard.press('ArrowRight'); };
      await next();
      await expect(dialog.locator('h2')).toHaveText('vertrag.pdf');
      await expect(dialog.locator('iframe.fp-frame')).toHaveAttribute('src', '/api/attachments/fp-pdf');
      await expect(dialog.locator('a[target="_blank"]')).toBeVisible();
      if (SHOTS) await page.screenshot({ path: `${SHOTS}/pdf-${theme}.png` });
      await next();
      await expect(dialog.locator('h2')).toHaveText('notiz.md');
      await expect(dialog.locator('.fp-markdown h1')).toHaveText('Hallo Welt');
      await expect(dialog.locator('.fp-markdown li')).toHaveCount(2);
      await expect(dialog.locator('script, [onerror]')).toHaveCount(0);
      if (SHOTS) await page.screenshot({ path: `${SHOTS}/markdown-${theme}.png` });
      await next();
      await expect(dialog.locator('.fp-table tbody tr')).toHaveCount(2);
      await expect(dialog.locator('.fp-table td').first()).toHaveText('Müller, Anna');
      await expect(dialog.locator('.fp-table td').nth(3)).toHaveText('Ber\nlin');
      if (SHOTS) await page.screenshot({ path: `${SHOTS}/csv-${theme}.png` });
      await next();
      await expect(dialog.locator('.code-block[data-language="json"]')).toBeVisible();
      await expect(dialog.locator('.code-block')).toContainText('"c": true');
      if (SHOTS) await page.screenshot({ path: `${SHOTS}/json-${theme}.png` });
      await next();
      const running = dialog.locator('iframe.fp-frame'); // HTML runs, but only in a frame of its own (html-preview.spec.js)
      await expect(running).toHaveAttribute('sandbox', 'allow-forms allow-scripts allow-pointer-lock');
      await expect(running.contentFrame().locator('h1')).toHaveText('Seite');
      await expect(dialog.locator('.chat-preview script, .chat-preview h1')).toHaveCount(0);
      if (SHOTS) await page.screenshot({ path: `${SHOTS}/html-${theme}.png` });
      await dialog.locator('[data-fp="next"]').click(); // the arrow keys belong to the page now
      await expect(dialog.locator('.fp-card')).toContainText('bericht.docx');
      await expect(dialog.locator('[data-fp="open-with"]')).toHaveCount(0); // the browser has no "Open with"
      await expect(dialog.locator('a[download="bericht.docx"]')).toBeVisible();
      if (SHOTS) await page.screenshot({ path: `${SHOTS}/office-${theme}.png` });
      await next(); // after the last one it starts again
      await expect(dialog.locator('h2')).toHaveText('bild.png');
      await page.keyboard.press('ArrowLeft');
      await expect(dialog.locator('h2')).toHaveText('bericht.docx');
      await page.keyboard.press('Escape');
      await expect(dialog).toHaveCount(0);
      expect(await page.evaluate(() => window.__pwn)).toBeUndefined();
      expect(errors).toEqual([]);
    } finally { await request.put('/api/settings', { data: { theme: 'dark' } }); }
  });
}

test('every document card is a button to the preview, also with the keyboard', async ({ page }) => {
  await open(page);
  const card = page.locator('.chat-doc[data-preview="fp-docx"]');
  await expect(card).toBeVisible();
  await card.focus();
  await page.keyboard.press('Enter');
  await expect(page.locator('.fp-dialog h2')).toHaveText('bericht.docx');
  await page.keyboard.press('Escape');
  await expect(page.locator('.fp-dialog')).toHaveCount(0);
  const pdf = page.locator('.chat-doc[data-preview="fp-pdf"]');
  await expect(pdf).not.toHaveAttribute('target', '_blank');
});

test('in the Mac app a file has "Öffnen mit": the default app first, then Finder', async ({ page }) => {
  await open(page, {
    native: () => {
      window.__calls = [];
      window.__TAURI__ = { core: { invoke: async (command, args) => {
        window.__calls.push([command, args]);
        if (command === 'file_open_with_apps') return { blocked: false, apps: [{ name: 'Pages', path: '/Applications/Pages.app', default: true }, { name: 'TextEdit', path: '/System/Applications/TextEdit.app', default: false }] };
        if (command === 'file_thumbnail') throw new Error('none');
        return null;
      } } };
    },
  });
  await page.locator('.chat-doc[data-preview="fp-docx"]').click();
  const dialog = page.locator('.fp-dialog');
  await expect(dialog.locator('.fp-card')).toBeVisible(); // no thumbnail: the card
  await dialog.locator('[data-fp="open-with"]').click();
  const items = page.locator('.context-menu__menu [role="menuitem"]');
  await expect(items).toHaveText(['Pages (Standard)', 'TextEdit', 'Im Finder zeigen']);
  // The app list was asked for once, already on the way to the button; no busy cursor.
  expect((await page.evaluate(() => window.__calls)).filter(([command]) => command === 'file_open_with_apps')).toHaveLength(1);
  await expect(dialog.locator('[data-fp="open-with"]')).not.toHaveCSS('cursor', 'progress');
  // Every row lights up under the pointer.
  for (const row of await items.all()) { await row.hover(); await expect(row).not.toHaveCSS('background-color', 'rgba(0, 0, 0, 0)'); }
  // The copy note is a section title, not a dead greyed-out row.
  await expect(page.locator('.context-menu__menu .menu-section__header')).toHaveText(/Kopie auf diesem Mac/);
  if (SHOTS) await page.screenshot({ path: `${SHOTS}/open-with-menu.png` });
  await items.nth(1).click();
  const calls = await page.evaluate(() => window.__calls);
  expect(calls).toContainEqual(['file_open_with_apps', { id: 'fp-docx' }]);
  expect(calls).toContainEqual(['file_open_with', { id: 'fp-docx', app: '/System/Applications/TextEdit.app' }]);
  await dialog.locator('[data-fp="open-with"]').click();
  await items.nth(2).click();
  expect((await page.evaluate(() => window.__calls)).at(-1)).toEqual(['file_open_with', { id: 'fp-docx', app: 'finder' }]);
});

test('the PDF under the "Öffnen mit" menu hides while the menu is open, then shows again', async ({ page }) => {
  // The Mac's own PDF view takes every mouse move over its area, also over a menu on top of it, so no row could light up.
  await open(page, {
    native: () => { window.__TAURI__ = { core: { invoke: async command => command === 'file_open_with_apps' ? { blocked: false, apps: [{ name: 'Vorschau', path: '/System/Applications/Preview.app', default: true }] } : null } }; },
  });
  await page.locator('.chat-doc[data-preview="fp-pdf"]').click();
  const dialog = page.locator('.fp-dialog'), frame = dialog.locator('iframe.fp-frame');
  await expect(frame).toBeVisible();
  // A frame elsewhere on the page, away from the menu, stays as it is.
  await page.evaluate(() => { const other = document.createElement('iframe'); other.id = 'far'; other.style.cssText = 'position:fixed;left:0;bottom:0;width:40px;height:40px'; document.body.append(other); });
  await dialog.locator('[data-fp="open-with"]').click();
  await expect(page.locator('.context-menu__menu [role="menuitem"]').first()).toBeVisible();
  await expect(frame).toHaveCSS('visibility', 'hidden');
  await expect(page.locator('#far')).toHaveCSS('visibility', 'visible');
  await page.keyboard.press('Escape');
  await expect(page.locator('.context-menu__menu')).toHaveCount(0);
  await expect(frame).toHaveCSS('visibility', 'visible');
  await expect(frame).not.toHaveAttribute('data-under-popover');
});

test('in full screen the "Öffnen mit" menu opens over the page, and closes with the full screen', async ({ page }) => {
  await open(page, {
    native: () => { window.__TAURI__ = { core: { invoke: async command => command === 'file_open_with_apps' ? { blocked: false, apps: [{ name: 'Safari', path: '/Applications/Safari.app', default: true }] } : null } }; },
  });
  await page.locator('.chat-doc[data-preview="fp-html"]').click();
  const dialog = page.locator('.fp-dialog'), frame = dialog.locator('iframe.fp-frame'), full = dialog.locator('[data-fp-page="full"]'), button = dialog.locator('[data-fp="open-with"]');
  await expect(frame.contentFrame().locator('h1')).toHaveText('Seite');
  test.skip(!(await full.count()), 'this browser has no full screen for pages');
  const rows = page.locator('.context-menu__menu [role="menuitem"]');
  const filled = () => page.evaluate(() => !!(document.fullscreenElement || document.webkitFullscreenElement));
  await button.click();
  await expect(page.locator('body > .popover')).toHaveCount(1); // without full screen it hangs where every menu does
  await button.click();
  await expect(rows).toHaveCount(0);
  await full.click();
  await expect.poll(filled).toBe(true);
  await button.click();
  await expect(rows).toHaveCount(2);
  await expect(page.locator('.fp-dialog > .popover')).toHaveCount(1);
  expect(await rows.first().evaluate(row => { const r = row.getBoundingClientRect(); return row.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)); })).toBe(true);
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowRight');
  await expect(dialog.locator('h2')).toHaveText('seite.html');
  await expect(page.locator('.context-menu__menu [role="menuitem"]:focus')).toHaveCount(1); // the arrow stayed in the menu
  await button.click();
  await expect(rows).toHaveCount(0);
  await expect(frame).not.toHaveAttribute('data-under-popover');
  await button.click();
  await expect(rows).toHaveCount(2);
  await page.evaluate(() => (document.exitFullscreen || document.webkitExitFullscreen).call(document));
  await expect.poll(filled).toBe(false);
  await expect(rows).toHaveCount(0);
  await expect(frame).not.toHaveAttribute('data-under-popover');
});

test('Escape closes the preview also after a click into the PDF', async ({ page }) => {
  // The Mac's PDF view is a document of its own in the frame and gets every key after a click into it.
  await open(page);
  await page.route('**/api/attachments/fp-pdf', route => route.fulfill({ contentType: 'text/html', body: '<body tabindex="0">PDF</body>' }));
  await page.locator('.chat-doc[data-preview="fp-pdf"]').click();
  const dialog = page.locator('.fp-dialog');
  await dialog.locator('iframe.fp-frame').contentFrame().locator('body').click();
  expect(await page.evaluate(() => document.activeElement.className)).toBe('fp-frame');
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
});

test('in the Mac app an office file shows the macOS thumbnail', async ({ page }) => {
  await open(page, {
    native: () => {
      const png = Uint8Array.from(atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=='), ch => ch.charCodeAt(0));
      window.__TAURI__ = { core: { invoke: async command => (command === 'file_thumbnail' ? png.buffer : null) } };
    },
  });
  await page.locator('.chat-doc[data-preview="fp-docx"]').click();
  await expect(page.locator('.fp-dialog .chat-preview img')).toHaveAttribute('src', /^data:image\/png;base64,/);
  await expect(page.locator('.fp-dialog .fp-card')).toHaveCount(0);
});

test('a slow "Öffnen mit" never opens a menu for another file, a closed window or twice', async ({ page }) => {
  await open(page, {
    native: () => {
      window.__calls = [];
      window.__release = [];
      window.__TAURI__ = { core: { invoke: (command, args) => {
        window.__calls.push([command, args]);
        if (command === 'file_thumbnail') return Promise.reject(new Error('none'));
        if (command === 'file_open_with_apps') return new Promise(resolve => window.__release.push(() => resolve({ blocked: false, apps: [{ name: 'Pages', path: '/Applications/Pages.app', default: true }] })));
        return Promise.resolve(null);
      } } };
    },
  });
  await page.locator('.chat-doc[data-preview="fp-docx"]').click();
  const dialog = page.locator('.fp-dialog'), button = dialog.locator('[data-fp="open-with"]');
  await button.click();
  await expect(button).toHaveAttribute('aria-busy', 'true');
  await button.click({ force: true }); // a second click while it loads does nothing
  expect((await page.evaluate(() => window.__calls)).filter(([command]) => command === 'file_open_with_apps')).toHaveLength(1);
  await page.keyboard.press('ArrowRight'); // leaf to another file while the app is still fetching
  await page.evaluate(() => window.__release.forEach(release => release()));
  await page.waitForTimeout(300);
  await expect(page.locator('.context-menu__menu')).toHaveCount(0);
  await expect(button).not.toHaveAttribute('aria-busy', 'true');
  // The window closes while the app fetches: no menu appears. The release above may also have answered an early ask for
  // the file now shown (hover and focus ask ahead), which would open the menu at once: leaf on to a file not asked yet.
  await page.keyboard.press('ArrowRight');
  await button.click();
  await expect(button).toHaveAttribute('aria-busy', 'true');
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await page.evaluate(() => window.__release.forEach(release => release()));
  await page.waitForTimeout(300);
  await expect(page.locator('.context-menu__menu')).toHaveCount(0);
});

test('the app\'s own message is shown, not a general one', async ({ page }) => {
  await open(page, {
    native: () => {
      window.__TAURI__ = { core: { invoke: async command => { throw command === 'file_thumbnail' ? 'Der Server verlangt ein Passwort. Die App kann die Datei nicht laden.' : 'Die Datei ist größer als 25 MB'; } } };
    },
  });
  await page.locator('.chat-doc[data-preview="fp-docx"]').click();
  await expect(page.locator('.fp-dialog .fp-card')).toContainText('Der Server verlangt ein Passwort');
  await page.locator('.fp-dialog [data-fp="open-with"]').click();
  await expect(page.locator('.toast, [role="status"]').filter({ hasText: 'größer als 25 MB' }).first()).toBeVisible();
});
