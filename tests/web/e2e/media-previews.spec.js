import { readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';

// Files in the chat show what they are (maintainer, 2026-12-01): picture, video player with its first frame, audio player,
// PDF to open, the first lines of a text file. Videos must load in WebKit too (byte ranges).
const MEDIA = [
  ['clip.mp4', 'video/mp4'],
  ['ton.m4a', 'audio/mp4'],
  ['bild.png', 'image/png'],
  ['bericht.pdf', 'application/pdf'],
  ['noten.csv', 'text/csv'],
];

// The page's own security rule blocked the preview: an attached video was an empty grey box.
test('an attached video shows its picture before it is sent', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bot = (await (await request.get('/api/bots')).json())[0];
  const refused = [];
  page.on('console', message => { if (/Content Security Policy|Refused to load/i.test(message.text())) refused.push(message.text()); });
  await page.goto(`/#bot=${bot.id}`);
  await page.locator('#chatFile').setInputFiles(new URL('../fixtures/media/clip.mp4', import.meta.url).pathname);
  const video = page.locator('#chatAttachments video');
  // 2: the picture itself is there. WebKit stops at the metadata (1) and paints nothing without a time in the address.
  await expect.poll(() => video.evaluate(element => element.readyState), { timeout: 15000 }).toBeGreaterThanOrEqual(2);
  expect(refused).toEqual([]);
});

test('pictures, videos, audio, PDFs and text files show a real preview in the chat', async ({ page, request }) => {
  test.setTimeout(90000);
  const before = await (await request.get('/api/settings')).json();
  await request.put('/api/settings', { data: { setupDone: true } });
  const bot = (await (await request.get('/api/bots')).json())[0];
  const ids = [];
  for (const [name, type] of MEDIA) {
    const response = await request.post(`/api/bots/${bot.id}/attachments?name=${encodeURIComponent(name)}`, {
      data: readFileSync(new URL(`../fixtures/media/${name}`, import.meta.url)),
      headers: { 'Content-Type': type },
    });
    expect(response.ok()).toBeTruthy();
    ids.push((await response.json()).id);
  }
  await request.post(`/api/bots/${bot.id}/messages`, { data: { text: 'Hier sind die Dateien.', attachments: ids } });
  await page.goto(`/#bot=${bot.id}`);

  const video = page.locator('.chat-player.video video').last();
  await expect(video).toBeVisible({ timeout: 15000 });
  await expect.poll(() => video.evaluate(element => element.readyState), { timeout: 15000 }).toBeGreaterThanOrEqual(1);
  expect(await video.evaluate(element => element.videoWidth)).toBe(320);
  await expect(video).toHaveAttribute('aria-label', 'clip.mp4');
  await expect(page.locator('.chat-player.audio').last()).toBeVisible();
  await expect(page.locator('.chat-player.audio .cp-time').last()).toHaveText(/^0:01$/, { timeout: 10000 });
  // The player's own button plays and pauses; the time and the label follow.
  const toggle = page.locator('.chat-player.video .cp-btn[data-cp="toggle"]').last();
  await page.locator('.chat-player.video').last().hover();
  await toggle.click();
  await expect(toggle).toHaveAttribute('aria-label', 'Pause');
  await toggle.click();
  await expect(toggle).toHaveAttribute('aria-label', 'Abspielen');
  await expect(page.locator('.chat-media img[alt="bild.png"]').last()).toBeVisible();
  // A document card opens the preview window (the link with `download` is what stays without script).
  const pdfCard = page.locator('a.chat-doc', { hasText: 'bericht.pdf' }).last();
  await expect(pdfCard).toHaveAttribute('data-preview', /.+/);
  await expect(pdfCard).toHaveAttribute('download', 'bericht.pdf');
  // A message with only a video or audio file still reaches the window ("Öffnen mit" in the Mac app): the player has a button.
  await page.locator('.chat-player.audio').last().locator('[data-preview]').click();
  await expect(page.locator('.fp-dialog audio')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('.fp-dialog')).toHaveCount(0);
  await pdfCard.click();
  await expect(page.locator('.fp-dialog h2')).toHaveText('bericht.pdf');
  await expect(page.locator('.fp-dialog iframe.fp-frame')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('a.chat-doc pre[data-snippet]').last()).toContainText('Mathe,2');
  await expect(page.locator('a.chat-doc', { hasText: 'noten.csv' }).last()).toContainText('CSV');

  // The server answers a byte range, so Safari and the Mac app can play the video.
  const ranged = await request.get(`/api/attachments/${ids[0]}`, { headers: { Range: 'bytes=0-9' } });
  expect(ranged.status()).toBe(206);
  expect(ranged.headers()['content-range']).toMatch(/^bytes 0-9\/\d+$/);
  expect((await ranged.body()).length).toBe(10);

  // A new message does not restart a playing video: the player is kept across the re-render.
  await video.evaluate(element => { element.dataset.kept = 'yes'; });
  await request.post(`/api/bots/${bot.id}/messages`, { data: { text: 'Noch eine Nachricht.' } });
  await expect(page.locator('.chat-entry', { hasText: 'Noch eine Nachricht.' }).last()).toBeVisible();
  await expect(page.locator('.chat-player.video video[data-kept="yes"]')).toHaveCount(1);

  await page.locator('.chat-player.video video').last().scrollIntoViewIfNeeded();
  await page.waitForTimeout(600);
  await page.screenshot({ path: test.info().outputPath('media-previews.png') });
  await request.put('/api/settings', { data: { setupDone: !!before.setupDone } });
});

test('a video this browser cannot play shows its name and size in the message box', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bot = (await (await request.get('/api/bots')).json())[0];
  await page.goto(`/#bot=${bot.id}`);
  await page.locator('#chatFile').setInputFiles([{ name: 'Clip.mkv', mimeType: 'video/x-matroska', buffer: Buffer.from('not a video') }]);
  const chip = page.locator('#chatAttachments .chat-attachment');
  await expect(chip).toHaveAttribute('data-variant', 'file');
  await expect(chip.locator('.chat-attachment__name')).toHaveText('Clip.mkv');
  await expect(chip.locator('.chat-attachment__size')).toBeVisible();
});

test('a picture this browser cannot draw (HEIC) shows as a file with its name, in the message box and in the chat', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bot = (await (await request.get('/api/bots')).json())[0];
  await page.goto(`/#bot=${bot.id}`);
  await page.locator('#chatFile').setInputFiles([{ name: 'IMG_1234.heic', mimeType: 'image/heic', buffer: Buffer.from('not a picture') }]);
  const chip = page.locator('#chatAttachments .chat-attachment');
  await expect(chip).toHaveAttribute('data-variant', 'file');
  await expect(chip.locator('.chat-attachment__name')).toHaveText('IMG_1234.heic');
  await expect(chip).not.toHaveAttribute('data-pending', 'true');
  if (process.env.SHOTS_DIR) await page.screenshot({ path: `${process.env.SHOTS_DIR}/heic-composer.png` });
  await page.locator('#chatInput').fill('Mein Foto');
  await page.locator('#chatInput').press('Enter');
  const card = page.locator('#chatColumn a.chat-doc', { hasText: 'IMG_1234.heic' });
  await expect(card).toContainText('HEIC');
  await expect(page.locator('#chatColumn .chat-media[aria-label^="IMG_1234.heic"]')).toHaveCount(0);
  if (process.env.SHOTS_DIR) await page.screenshot({ path: `${process.env.SHOTS_DIR}/heic-chat.png` });
  // Drawn again, it stays a card from the start.
  await page.evaluate(() => { window.pictures = 0; new MutationObserver(() => { if (document.querySelector('#chatColumn .chat-media[aria-label^="IMG_1234.heic"]')) window.pictures++; }).observe(document.querySelector('#chatColumn'), { childList: true, subtree: true }); });
  await request.post(`/api/bots/${bot.id}/messages`, { data: { text: 'Und noch eine Zeile.' } });
  await expect(page.locator('.chat-entry', { hasText: 'Und noch eine Zeile.' }).last()).toBeVisible();
  await expect(card).toHaveCount(1);
  expect(await page.evaluate(() => window.pictures)).toBe(0);
});

// The connection was gone when the video was asked for: the player kept its error through every later draw.
test('a video that did not load is asked for again with the next draw', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bot = await (await request.post('/api/bots', { data: { name: 'Filmka', harness: 'claude' } })).json();
  try {
    const file = await (await request.post(`/api/bots/${bot.id}/attachments?name=clip.mp4`, {
      data: readFileSync(new URL('../fixtures/media/clip.mp4', import.meta.url)), headers: { 'Content-Type': 'video/mp4' },
    })).json();
    await request.post(`/api/bots/${bot.id}/messages`, { data: { text: 'Das Video.', attachments: [file.id] } });
    let gone = true;
    await page.route(new RegExp(`/api/attachments/${file.id}$`), route => (gone ? route.abort() : route.continue()));
    await page.goto(`/#bot=${bot.id}`);
    const video = page.locator('.chat-player.video video');
    await expect.poll(() => video.evaluate(el => !!el.error), { timeout: 15000 }).toBe(true);
    gone = false;
    await request.post(`/api/bots/${bot.id}/messages`, { data: { text: 'Noch eine Zeile.' } });
    await expect.poll(() => video.evaluate(el => !el.error && el.readyState >= 1), { timeout: 15000 }).toBe(true);
  } finally { await request.delete(`/api/bots/${bot.id}`); }
});
