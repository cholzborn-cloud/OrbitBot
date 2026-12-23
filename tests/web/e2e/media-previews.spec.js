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
