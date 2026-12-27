import { expect, test } from '@playwright/test';

/** Settings of 0.5.15: what is left per program, dictation on server or Mac, the skills as cards. */
const json = (body, status = 200) => ({ status, contentType: 'application/json', body: JSON.stringify(body) });
const settings = (page, name) => page.evaluate(target => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: target }, cancelable: true })), name);

async function start(page) {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.request.put('/api/settings', { data: { setupDone: true, name: 'Test', language: 'de' } });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  return errors;
}

// The choice is stored on the shared server: a failed test must not leave it on the Mac.
test.afterEach(async ({ page }) => { await page.request.put('/api/settings', { data: { dictationOn: 'server' } }); });

test('Nutzung: what is left per program with its renewal, and an honest line without figures', async ({ page }) => {
  await page.route('**/api/provider-limits', route => route.fulfill(json({ providers: [
    { harness: 'claude', windows: [{ kind: 'session', label: '', usedPercent: 25, resetsAt: Date.now() + 3 * 3_600_000 }], limitedUntil: null },
    { harness: 'codex', windows: [], limitedUntil: null },
  ] })));
  const errors = await start(page);
  await settings(page, 'usage');
  const left = page.locator('[data-anchor="left"]');
  await expect(left.getByRole('meter')).toHaveCount(1);
  await expect(left.getByRole('meter')).toHaveAttribute('aria-valuenow', '75');
  await expect(left).toContainText('erneuert sich');
  await expect(left).toContainText('Meldet keine Angaben');
  expect(errors).toEqual([]);
});

test('Nutzung: a server without the route shows no empty section', async ({ page }) => {
  await page.route('**/api/provider-limits', route => route.fulfill(json({ error: 'not found' }, 404)));
  const errors = await start(page);
  await settings(page, 'usage');
  await expect(page.locator('#settingsContent h1')).toHaveText('Nutzung');
  await expect(page.locator('[data-anchor="left"]')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('Diktieren: on the server or on this Mac, saved as the setting dictationOn', async ({ page }) => {
  await page.addInitScript(() => {
    window.__TAURI__ = { core: { invoke: async command => command === 'dictation_state' ? { supported: true, state: 'ready', progress: null, error: null } : command === 'permission_status' ? { screen: true, input: true } : null } };
  });
  await page.route('**/api/state', async route => {
    const response = await route.fetch(), body = await response.json();
    return route.fulfill({ response, json: { ...body, speech: true, can: { ...body.can, speech: true } } });
  });
  const errors = await start(page);
  await settings(page, 'workspace');
  const where = page.locator('#setting-dictation');
  await expect.poll(() => where.evaluate(element => element.value)).toBe('server');
  await where.locator('.select__trigger').click();
  await page.getByRole('option', { name: 'Auf diesem Mac' }).click();
  await expect.poll(async () => (await (await page.request.get('/api/settings')).json()).dictationOn).toBe('mac');
  await expect(page.locator('[data-action="mac-dictation-remove"]')).toBeVisible();
  await page.request.put('/api/settings', { data: { dictationOn: 'server' } });
  expect(errors).toEqual([]);
});

test('Skills: each one is a card that opens', async ({ page }) => {
  await page.route('**/api/skills', route => route.request().method() === 'GET' ? route.fulfill(json([{ name: 'reise', title: 'Reise vorbereiten', description: 'Sucht Züge.' }])) : route.continue());
  const errors = await start(page);
  await settings(page, 'skills');
  await expect(page.locator('.st-skills .st-skill')).toHaveCount(1);
  await expect(page.locator('.st-skill')).toContainText('Reise vorbereiten');
  expect(errors).toEqual([]);
});

// Chosen "this Mac": the recording never goes to the server, whatever the Mac says about itself.
for (const [name, state] of [['ready', { supported: true, state: 'ready' }], ['partial', { supported: true, state: 'ready', partial: true }], ['not loaded yet', 'late'], ['error', { supported: true, state: 'error', error: 'Kein Sprachmodell' }]]) {
  test(`Diktieren auf dem Mac (${name}): nothing goes to the server`, async ({ page }) => {
    await page.addInitScript(state => {
      window.__TAURI__ = { core: { invoke: async command => {
        if (command === 'dictation_state') {
          if (state !== 'late') return state;
          await new Promise(resolve => setTimeout(resolve, 2500)); // still unknown while the recording ends
          return { supported: true, state: 'ready' };
        }
        if (command === 'dictation_transcribe') {
          if (!state.partial || window.__again) return { text: 'Hallo vom Mac' };
          window.__again = true;
          return { text: 'Hallo', partial: true, notice: 'Nur der Anfang wurde erkannt.' };
        }
        return null;
      } } };
      Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: { getUserMedia: async () => ({ getTracks: () => [{ stop() {} }] }) } });
      window.MediaRecorder = class {
        constructor() { this.state = 'inactive'; this.mimeType = 'audio/mp4'; }
        start() { this.state = 'recording'; }
        stop() { this.state = 'inactive'; this.ondataavailable({ data: new Blob(['ton']) }); this.onstop(); }
      };
    }, state);
    let uploads = 0;
    await page.route('**/api/transcribe', route => { uploads++; return route.fulfill(json({ text: 'Server' })); });
    await page.route('**/api/state', async route => {
      const response = await route.fetch(), body = await response.json();
      return route.fulfill({ response, json: { ...body, speech: true, can: { ...body.can, speech: true } } });
    });
    if (!(await (await page.request.get('/api/bots')).json()).length) await page.request.post('/api/bots', { data: { name: 'Orbi' } });
    await page.request.put('/api/settings', { data: { dictationOn: 'mac' } });
    const errors = await start(page);
    await page.locator('#chatInput').fill('');
    await page.locator('#chatMic').click();
    if (state.state !== 'error') await page.locator('[data-dictation-ok]').click();
    if (state.state === 'error') {
      // Said before anyone speaks: nothing is recorded.
      await expect(page.locator('#chatError')).toContainText('Kein Sprachmodell');
      await expect(page.locator('#chatForm')).not.toHaveClass(/\bdictation\b/);
      await page.locator('#chatError [data-dictation-settings]').click();
      await expect(page.locator('#settingsWindow.open')).toBeVisible();
    } else if (state.partial) {
      // The part is in the field, the notice says so, and the recording is still there; the retry replaces the part.
      await expect(page.locator('#chatInput')).toHaveValue('Hallo');
      await expect(page.locator('#chatError')).toContainText('Nur der Anfang wurde erkannt.');
      await page.locator('#chatError [data-dictation-again]').click();
      await expect(page.locator('#chatInput')).toHaveValue('Hallo vom Mac');
      await expect(page.locator('#chatError')).toBeHidden();
    } else await expect(page.locator('#chatInput')).toHaveValue('Hallo vom Mac');
    expect(uploads).toBe(0);
    await page.request.put('/api/settings', { data: { dictationOn: 'server' } });
    expect(errors).toEqual([]);
  });
}

test('"Das bist du" and one Orbi: the new sentences, and what stands in without them', async ({ page }) => {
  if (!(await (await page.request.get('/api/bots')).json()).length) await page.request.post('/api/bots', { data: { name: 'Orbi' } });
  const [bot] = await (await page.request.get('/api/bots')).json();
  const last = { text: '## Über dich\nDu studierst.\n\n## Offene Punkte\n- Ticket', now: 'Gerade zählt die Klausur.', orbis: [{ botId: bot.id, line: 'Sortiert die Post.', keyword: 'Post', text: 'Der Vermieter geht vor.' }], at: Date.now(), model: 'claude-sonnet-5-6', harness: 'claude' };
  await page.route('**/api/memory/summary', route => route.fulfill(json({ running: false, startedAt: null, error: null, last })));
  await page.route(`**/api/bots/${bot.id}/memory`, route => route.fulfill(json({ text: '', user: '' })));
  const errors = await start(page);
  await settings(page, 'knowledge');
  await page.locator('[data-action="memory-summary-last"]').click();
  const portrait = page.getByRole('dialog', { name: 'Das bist du' });
  await expect(portrait.locator('.st-you')).toHaveText('Du studierst.');
  await expect(portrait.locator('.st-now')).toHaveText('Gerade zählt die Klausur.');
  await expect(portrait.locator('.st-portrait li').filter({ hasText: bot.name }).first()).toContainText('sortiert die Post.');
  await page.keyboard.press('Escape');
  await expect(portrait).toHaveCount(0);
  await page.locator(`[data-memory-bot="${bot.id}"]`).click();
  const one = page.getByRole('dialog', { name: `Gedächtnis von ${bot.name}` });
  await expect(one.locator('.st-mem-head')).toContainText('Sortiert die Post.');
  await expect(one.locator('.st-know')).toContainText(['Der Vermieter geht vor.']);
  await page.keyboard.press('Escape');
  await expect(one).toHaveCount(0);
  await expect(page.locator('#settingsWindow')).toHaveClass(/\bopen\b/);
  expect(errors).toEqual([]);
});

test('"Das bist du" folds the other topics under "Mehr"; a changed memory shows its own entries again', async ({ page }) => {
  const [bot] = await (await page.request.get('/api/bots')).json();
  const last = { text: '## Über dich\nDu studierst.\n\n## Offene Punkte\n- Ticket buchen', now: '', orbis: [{ botId: bot.id, line: 'Sortiert die Post.', keyword: '', text: 'Alter Satz.' }], at: 1000, readAt: 1000, model: 'claude-sonnet-5-6', harness: 'claude' };
  await page.route('**/api/memory/summary', route => route.fulfill(json({ running: false, startedAt: null, error: null, last })));
  await page.route(`**/api/bots/${bot.id}/memory`, route => route.fulfill(json({ text: '# MEMORY\n- Neuer Eintrag', user: '', changedAt: 2000 })));
  await start(page);
  await settings(page, 'knowledge');
  await page.locator('[data-action="memory-summary-last"]').click();
  const portrait = page.getByRole('dialog', { name: 'Das bist du' });
  await expect(portrait.getByText('Ticket buchen')).toBeHidden();
  await portrait.locator('.st-details > summary').click();
  await expect(portrait.getByText('Ticket buchen')).toBeVisible();
  await page.keyboard.press('Escape');
  await page.locator(`[data-memory-bot="${bot.id}"]`).click();
  const one = page.getByRole('dialog', { name: `Gedächtnis von ${bot.name}` });
  await expect(one.locator('.st-know b').first()).toHaveText('Neuer Eintrag');
  await expect(one).not.toContainText('Alter Satz.');
});

test('a second try keeps the recording and a new one asks first', async ({ page }) => {
  await page.addInitScript(() => {
    // Replaced as a whole: WebKit can drop a method set on the object itself and then asks for the real microphone.
    const getUserMedia = async () => new AudioContext().createMediaStreamDestination().stream;
    Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: { getUserMedia } });
    window.MediaRecorder = class { constructor() { this.state = 'inactive'; this.mimeType = 'audio/webm'; } start() { this.state = 'recording'; } stop() { this.state = 'inactive'; this.ondataavailable({ data: new Blob(['x']) }); this.onstop(); } };
  });
  await page.route('**/api/state', async route => { const res = await route.fetch(); return route.fulfill({ response: res, json: { ...await res.json(), speech: true } }); });
  const answers = [{ status: 200, body: { text: 'Hallo', partial: true } }, { status: 500, body: { error: 'x' } }, { status: 200, body: { text: 'Hallo Welt' } }];
  await page.route('**/api/transcribe', route => { const next = answers.shift(); return route.fulfill({ status: next.status, contentType: 'application/json', body: JSON.stringify(next.body) }); });
  await start(page);
  const input = page.locator('#chatInput');
  await page.locator('#chatMic').click();
  await page.locator('[data-dictation-ok]').click();
  await expect(input).toHaveValue('Hallo');
  await page.locator('#chatMic').click();
  const ask = page.getByRole('alertdialog', { name: 'Letzte Aufnahme verwerfen?' });
  await expect(ask).toBeVisible();
  await page.keyboard.press('Escape');
  await page.locator('[data-dictation-again]').click();
  await expect(page.locator('#chatError')).toContainText('Deine Aufnahme ist noch da.');
  await page.locator('[data-dictation-again]').click();
  await expect(input).toHaveValue('Hallo Welt');
});
