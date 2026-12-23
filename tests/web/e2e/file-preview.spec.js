import { expect, test } from '@playwright/test';

// A diff or a source file in the chat is a card that opens a preview (chat plan D17): lines with colours, read-only, the first
// MB only, and a file chip in the text opens the same preview. The chat's messages are mocked. With SHOTS_DIR set the spec
// also saves screenshots (light and dark).
const SHOTS = process.env.SHOTS_DIR;

const DIFF = [
  'diff --git a/src/rechner.rs b/src/rechner.rs',
  '--- a/src/rechner.rs',
  '+++ b/src/rechner.rs',
  '@@ -3,5 +3,6 @@ fn summe(liste: &[i64]) -> i64 {',
  '     let mut summe = 0;',
  '-    for zahl in liste.iter() {',
  '+    for zahl in liste {',
  '         summe += zahl;',
  '     }',
  '+    // Leere Liste ergibt 0.',
  '     summe',
].join('\n');
const FILE = { id: 'diff-file-1', name: 'fix.diff', mediaType: 'text/x-diff', size: DIFF.length };

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  if (!bots.some(bot => bot.name === 'Orbi')) await request.post('/api/bots', { data: { name: 'Orbi' } });
});

async function open(page, ranges) {
  const me = (await (await page.request.get('/api/bots')).json()).find(bot => bot.name === 'Orbi');
  const now = Date.now();
  const messages = [
    { id: 1, botId: me.id, role: 'user', text: 'Zeig mir die Änderung.', at: now - 4 * 60000, status: 'done' },
    { id: 2, botId: me.id, role: 'bot', text: 'Fertig. Die Änderung steht in [fix.diff](datei:/orbitbot/workspace/fix.diff).', attachments: [FILE], at: now - 3 * 60000, status: 'done' },
  ];
  await page.addInitScript(() => { window.EventSource = class { constructor() { window.__stream = this; } close() {} }; });
  await page.route(url => url.pathname === `/api/bots/${me.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.continue());
  await page.route(`**/api/attachments/${FILE.id}`, route => {
    ranges.push(route.request().headers().range || '');
    return route.fulfill({ status: 206, contentType: 'text/x-diff', body: DIFF });
  });
  await page.goto('/');
  await expect(page.locator('#chatColumn .chat-entry').first()).toBeVisible();
  return me;
}

for (const theme of ['light', 'dark']) {
  test(`a diff card opens a coloured read-only preview by mouse and keyboard (${theme})`, async ({ page, request }) => {
    await request.put('/api/settings', { data: { theme } });
    try {
      const ranges = [];
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      await page.emulateMedia({ colorScheme: theme });
      await open(page, ranges);
      const card = page.locator('.chat-doc[data-preview]');
      await expect(card).toHaveCount(1);
      await expect(card).toContainText('fix.diff');
      await expect(card).toContainText('DIFF');
      if (SHOTS) await page.screenshot({ path: `${SHOTS}/s3-diff-card-${theme}.png` });
      await card.click();
      const dialog = page.locator('.chat-text-dialog');
      await expect(dialog).toBeVisible();
      await expect(dialog.locator('.code-block[data-language="diff"]')).toBeVisible();
      // + and - lines carry their own classes (and so colours), the hunk header too.
      await expect(dialog.locator('.line--add').first()).toContainText('for zahl in liste {');
      await expect(dialog.locator('.line--del').first()).toContainText('liste.iter()');
      await expect(dialog.locator('.line--hunk, .line--meta').first()).toBeVisible();
      const added = await dialog.locator('.line--add').first().evaluate(el => getComputedStyle(el).backgroundColor);
      const plain = await dialog.locator('.line:not([class*="line--"])').first().evaluate(el => getComputedStyle(el).backgroundColor);
      expect(added).not.toBe(plain);
      // Read-only: no editable field, no input.
      await expect(dialog.locator('input, textarea, [contenteditable="true"]')).toHaveCount(0);
      // Only the first megabyte is asked for.
      expect(ranges).toContain('bytes=0-1048575'); // the card's snippet asked for 4 KB before
      await expect(dialog.locator('a[download]')).toHaveAttribute('download', 'fix.diff');
      if (SHOTS) { await page.waitForTimeout(400); await page.screenshot({ path: `${SHOTS}/s3-diff-preview-${theme}.png` }); }
      await page.keyboard.press('Escape');
      await expect(dialog).toHaveCount(0);
      // Keyboard: the card is a link; Enter opens the preview, Escape closes it again.
      await card.focus();
      await page.keyboard.press('Enter');
      await expect(page.locator('.chat-text-dialog')).toBeVisible();
      await page.keyboard.press('Escape');
      await expect(page.locator('.chat-text-dialog')).toHaveCount(0);
      expect(errors).toEqual([]);
    } finally { await request.put('/api/settings', { data: { theme: 'dark' } }); }
  });
}

test('a file chip in the text opens the preview of the file shown in this chat', async ({ page }) => {
  await open(page, []);
  const chip = page.locator('#chatColumn [data-slot="markdown-path"]').first();
  await expect(chip).toContainText('fix.diff');
  await chip.click();
  await expect(page.locator('.chat-text-dialog .code-block')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('.chat-text-dialog')).toHaveCount(0);
  await chip.focus();
  await page.keyboard.press('Enter');
  await expect(page.locator('.chat-text-dialog')).toBeVisible();
});
