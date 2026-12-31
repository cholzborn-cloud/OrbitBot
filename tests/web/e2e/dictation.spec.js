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

test('a finished dictation takes the keyboard only while nobody works elsewhere', async ({ page, request }) => {
  await request.put('/api/settings', { data: { setupDone: true, language: 'de', dictationOn: 'server' } });
  if (!(await (await request.get('/api/bots')).json()).length) await request.post('/api/bots', { data: { name: 'Orbi' } });
  await page.addInitScript(() => {
    Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: { getUserMedia: async () => ({ getTracks: () => [{ stop() {} }] }) } });
    window.MediaRecorder = class {
      constructor() { this.state = 'inactive'; this.mimeType = 'audio/webm'; }
      start() { this.state = 'recording'; }
      stop() { this.state = 'inactive'; this.ondataavailable?.({ data: new Blob(['ton']) }); this.onstop?.(); }
    };
  });
  await page.route('**/api/state', async route => { const response = await route.fetch(); return route.fulfill({ response, json: { ...await response.json(), speech: true } }); });
  // The answer waits until the test lets it go; `fail` once.
  let release, fail = false;
  await page.route('**/api/transcribe', async route => {
    if (fail) { fail = false; return route.fulfill({ status: 500, json: { error: 'kaputt', code: 'internal' } }); }
    await new Promise(resolve => { release = resolve; });
    return route.fulfill({ json: { text: 'Guten Morgen' } });
  });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.waitForTimeout(500); // the first resync brought the stubbed state
  const input = page.locator('#chatInput');
  const speak = async () => { release = null; await page.locator('#chatMic').click(); await page.locator('[data-dictation-ok]').click(); };
  const answer = async () => { await expect.poll(() => !!release).toBe(true); release(); };
  await input.fill('');

  await speak();
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'profile' }, cancelable: true })));
  const name = page.locator('#settingsContent [data-input-setting="name"]');
  await name.focus();
  await answer();
  await expect(input).toHaveValue('Guten Morgen');
  await expect(name).toBeFocused();
  await page.locator('#settingsWindow [data-close-settings]').click();

  await input.fill('');
  await speak();
  await answer();
  await expect(input).toHaveValue('Guten Morgen');
  await expect(input).toBeFocused();

  await input.fill('');
  fail = true;
  await speak();
  release = null;
  await page.locator('[data-dictation-again]').click();
  await answer();
  await expect(input).toHaveValue('Guten Morgen');
  await expect(input).toBeFocused();
  await input.fill('');
});
