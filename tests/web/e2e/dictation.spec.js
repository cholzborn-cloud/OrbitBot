import { expect, test } from '@playwright/test';

// The microphone is granted late (the permission question): a second press in that time must not start a second
// recording whose stream nobody stops. getUserMedia and MediaRecorder are stand-ins.
test('a double press on the microphone records once, and every track stops with it', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  if (!(await (await request.get('/api/bots')).json()).length) await request.post('/api/bots', { data: { name: 'Orbi' } });
  await page.addInitScript(() => {
    window.__tracks = [];
    const getUserMedia = () => new Promise(resolve => setTimeout(() => {
      const track = { stopped: false, stop() { this.stopped = true; } };
      window.__tracks.push(track);
      resolve({ getTracks: () => [track] });
    }, 300));
    Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: { getUserMedia } });
    window.MediaRecorder = class {
      constructor() { this.state = 'inactive'; }
      start() { this.state = 'recording'; }
      stop() { this.state = 'inactive'; this.onstop?.(); }
    };
  });
  await page.route('**/api/state', async route => {
    const response = await route.fetch(), state = await response.json();
    return route.fulfill({ response, json: { ...state, speech: true } });
  });
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.waitForTimeout(500); // the first resync brought the stubbed state
  await page.locator('#chatMic').evaluate(button => { button.click(); button.click(); });
  await page.locator('[data-dictation-discard]').click();
  await page.waitForTimeout(600);
  expect(await page.evaluate(() => window.__tracks.map(track => track.stopped))).toEqual([true]);
  expect(errors).toEqual([]);
});
