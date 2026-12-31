import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';

/** Settings > "Diktieren" in the Mac app: the speech models of this Mac. The Mac app is a stand-in that keeps the same
 *  state as apps/macos/src/speech_models.rs. DICTATION_SHOTS=<folder> also writes the pictures. */
const SHOTS = process.env.DICTATION_SHOTS;
const MB = 1e6;
const MODELS = {
  de: [
    { id: 'parakeet-ultra', name: 'Parakeet Ultra', by: 'Moondream', base: 'NVIDIA', size: 740363168, languages: '25 Sprachen', text: 'Schnell und genau. Erkennt die gesprochene Sprache selbst.', recommended: true },
    { id: 'canary-180m-flash', name: 'Canary 180M Flash', by: 'NVIDIA', size: 218447648, languages: 'Deutsch und Englisch', text: 'Klein und sehr schnell, macht aber mehr Fehler. Schreibt in der Sprache der App.' },
    { id: 'cohere-transcribe-2', name: 'Cohere Transcribe 2.0', by: 'Cohere', size: 2352361856, languages: '14 Sprachen', text: 'Am genauesten, aber groß und langsamer. Für Macs mit mindestens 16 GB Speicher.', license: 'Apache 2.0', licenseUrl: 'https://www.apache.org/licenses/LICENSE-2.0' },
  ],
  en: [
    { id: 'parakeet-ultra', name: 'Parakeet Ultra', by: 'Moondream', base: 'NVIDIA', size: 740363168, languages: '25 languages', text: 'Fast and accurate. Recognises the spoken language by itself.', recommended: true },
    { id: 'canary-180m-flash', name: 'Canary 180M Flash', by: 'NVIDIA', size: 218447648, languages: 'German and English', text: 'Small and very fast, but makes more mistakes. Writes in the language of the app.' },
    { id: 'cohere-transcribe-2', name: 'Cohere Transcribe 2.0', by: 'Cohere', size: 2352361856, languages: '14 languages', text: 'The most accurate, but large and slower. For Macs with at least 16 GB of memory.', license: 'Apache 2.0', licenseUrl: 'https://www.apache.org/licenses/LICENSE-2.0' },
  ],
};

async function mac(page, { language = 'de', theme = 'light', change = {}, apple = 'ready', dictationOn = 'mac', answer = { text: 'Morgen um acht treffen wir uns am Bahnhof.', by: 'Parakeet Ultra' } } = {}) {
  const models = MODELS[language].map(model => ({ license: 'CC BY 4.0', licenseUrl: 'https://creativecommons.org/licenses/by/4.0/', base: null, url: 'https://huggingface.co/x', state: 'absent', loaded: 0, free: 48 * 1e9, fits: true, active: false, error: null, ...model, ...change[model.id] }));
  await page.addInitScript(({ models, apple, answer }) => {
    const calls = [], state = { models, apple };
    Object.assign(window, { __calls: calls, __mac: state });
    const say = () => {
      const active = state.models.find(model => model.active);
      return { supported: true, state: active ? 'ready' : state.apple, progress: null, error: null, models: structuredClone(state.models), apple: { state: state.apple, error: null, active: !active } };
    };
    window.__TAURI__ = { core: { invoke: async (command, args) => {
      if (command === 'dictation_state') return say();
      if (command === 'permission_status') return { screen: true, input: true };
      if (command === 'dictation_install') { calls.push(['install']); state.apple = 'ready'; return say(); }
      if (command === 'dictation_remove') { calls.push(['off']); state.apple = 'absent'; return say(); }
      if (command === 'dictation_transcribe') { calls.push(['transcribe', args.mime]); return answer; }
      if (command === 'dictation_model') {
        calls.push([args.action, args.id]);
        const model = state.models.find(one => one.id === args.id);
        if (args.action === 'load') Object.assign(model, { state: 'loading', error: null, loaded: model.loaded || 3e6 });
        if (args.action === 'cancel') model.state = 'paused';
        if (args.action === 'remove') await new Promise(done => setTimeout(done, window.__slow || 0));
        if (args.action === 'remove') Object.assign(model, { state: 'absent', loaded: 0, active: false });
        if (args.action === 'use') for (const one of state.models) one.active = one.id === args.id;
        return say();
      }
      return null;
    } } };
    window.__tracks = [];
    Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: { getUserMedia: async () => { const track = { stopped: false, stop() { this.stopped = true; } }; window.__tracks.push(track); return { getTracks: () => [track] }; } } });
    window.MediaRecorder = class {
      constructor() { this.state = 'inactive'; this.mimeType = 'audio/mp4'; }
      start() { this.state = 'recording'; }
      stop() { this.state = 'inactive'; this.ondataavailable({ data: new Blob(['ton']) }); this.onstop?.(); }
    };
  }, { models, apple, answer });
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  // The language stands from the start: else the page loads once more in it, in the middle of the test.
  await page.addInitScript(value => localStorage.setItem('orbit.lang', value), language);
  await page.request.put('/api/settings', { data: { setupDone: true, name: 'Test', language, theme, dictationOn } });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'dictation' }, cancelable: true })));
  await expect(page.locator('[data-model-row="parakeet-ultra"]')).toBeVisible();
  return errors;
}
const row = (page, id) => page.locator(`[data-model-row="${id}"]`);
const set = (page, id, change) => page.evaluate(([id, change]) => Object.assign(window.__mac.models.find(model => model.id === id), change), [id, change]);
const calls = page => page.evaluate(() => window.__calls);
async function shot(page, name) {
  if (!SHOTS) return;
  mkdirSync(SHOTS, { recursive: true });
  await page.waitForTimeout(400);
  await page.screenshot({ path: join(SHOTS, `${name}.png`) });
}

test.afterEach(async ({ page }) => { await page.request.put('/api/settings', { data: { dictationOn: 'server', language: 'de', theme: 'dark' } }); });

test('a model is downloaded after a click, can be stopped and resumed, used and deleted', async ({ page }) => {
  const errors = await mac(page);
  const ultra = row(page, 'parakeet-ultra');
  await expect(ultra).toContainText('Empfohlen');
  await expect(ultra).toContainText('740 MB');
  await expect(row(page, 'cohere-transcribe-2')).toContainText('2,4 GB');
  await expect(row(page, 'apple')).toContainText('Aktiv');
  const credits = page.locator('.dm-credits');
  await expect(credits).toContainText('Parakeet Ultra (Moondream, auf Basis von NVIDIA, CC BY 4.0)');
  await expect(credits.locator('p')).toBeHidden(); // folded, one click away
  await credits.locator('summary').click();
  await expect(credits.getByRole('link', { name: 'Apache 2.0' })).toBeVisible();
  await expect(credits.getByRole('link', { name: 'Apache 2.0' })).toHaveAttribute('href', 'https://www.apache.org/licenses/LICENSE-2.0');
  await credits.locator('summary').click();
  // The try stands above the models and names what is in use.
  expect(await page.locator('#settingsContent [data-anchor]').evaluateAll(parts => parts.map(part => part.dataset.anchor))).toEqual(['dictation-try', 'speech']);
  await expect(page.locator('.dm-now')).toHaveText('Du diktierst mit Apple-Spracherkennung');
  expect(await calls(page)).toEqual([]); // nothing is loaded by itself
  await shot(page, 'start');

  await ultra.getByRole('button', { name: 'Laden' }).click();
  await expect(ultra.getByRole('progressbar', { name: 'Parakeet Ultra' })).toBeVisible();
  await set(page, 'parakeet-ultra', { loaded: 312 * MB });
  await expect(ultra).toContainText('312 MB von 740 MB');
  await expect(ultra.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '42');
  await shot(page, 'laedt');
  await ultra.getByRole('button', { name: 'Abbrechen' }).click();
  await expect(ultra).toContainText('Angehalten: 312 MB von 740 MB');
  await shot(page, 'angehalten');
  await ultra.getByRole('button', { name: 'Fortsetzen' }).click();
  await set(page, 'parakeet-ultra', { state: 'checking', loaded: 740363168 });
  await expect(ultra).toContainText('Wird geprüft');
  await set(page, 'parakeet-ultra', { state: 'ready' });
  await ultra.getByRole('button', { name: 'Benutzen' }).click();
  await expect(ultra).toContainText('Aktiv');
  await expect(page.locator('.dm-now')).toHaveText('Du diktierst mit Parakeet Ultra');
  await expect(row(page, 'apple').getByRole('button', { name: 'Benutzen' })).toBeVisible();
  await shot(page, 'aktiv');
  await ultra.getByRole('button', { name: 'Löschen' }).click();
  await expect(page.locator('.modal.open')).toContainText('Danach diktierst du mit Apple.');
  // A recording at work is finished first: the dialog waits and says so.
  await page.evaluate(() => { window.__slow = 600; });
  await page.locator('.modal.open').getByRole('button', { name: 'Löschen' }).click();
  await expect(page.locator('.modal.open .btn.busy')).toBeVisible();
  await expect(ultra.getByRole('button', { name: 'Laden' })).toBeVisible();
  expect(await calls(page)).toEqual([['load', 'parakeet-ultra'], ['cancel', 'parakeet-ultra'], ['load', 'parakeet-ultra'], ['use', 'parakeet-ultra'], ['remove', 'parakeet-ultra']]);
  expect(errors).toEqual([]);
});

test('by keyboard the focus stays in the row of the model, and a paused download says when the room is gone', async ({ page }) => {
  await mac(page);
  const ultra = row(page, 'parakeet-ultra');
  await ultra.getByRole('button', { name: 'Laden' }).focus();
  await page.keyboard.press('Enter');
  await expect(ultra.getByRole('button', { name: 'Abbrechen' })).toBeFocused();
  await set(page, 'parakeet-ultra', { loaded: 312 * MB });
  await expect(ultra).toContainText('312 MB von 740 MB');
  await page.keyboard.press('Enter');
  await expect(ultra.getByRole('button', { name: 'Fortsetzen' })).toBeFocused();
  // After "Benutzen" only "Löschen" or "Ausschalten" are left: a second Enter must not press them.
  await page.keyboard.press('Enter');
  await expect(ultra.getByRole('button', { name: 'Abbrechen' })).toBeFocused();
  await set(page, 'parakeet-ultra', { state: 'ready' });
  await ultra.getByRole('button', { name: 'Benutzen' }).focus();
  await page.keyboard.press('Enter');
  await expect(ultra).toContainText('Aktiv');
  await expect(ultra).toBeFocused();
  const apple = row(page, 'apple');
  await apple.getByRole('button', { name: 'Benutzen' }).focus();
  await page.keyboard.press('Enter');
  await expect(apple).toContainText('Aktiv');
  await expect(apple).toBeFocused();
  await mac(page, { change: { 'parakeet-ultra': { state: 'paused', loaded: 312 * MB, fits: false, free: 100 * MB } } });
  await expect(ultra).toContainText('Angehalten: 312 MB von 740 MB');
  await expect(ultra).toContainText('zu wenig Platz auf dem Mac (100 MB frei)');
  await expect(ultra.getByRole('button', { name: 'Fortsetzen' })).toBeDisabled();
});

test('with the server in use the models are still there, and "Benutzen" changes to this Mac', async ({ page }) => {
  await page.route('**/api/state', async route => { const answer = await route.fetch(); const state = await answer.json(); await route.fulfill({ response: answer, json: { ...state, speech: true, can: { ...state.can, speech: true } } }); });
  await mac(page, { dictationOn: 'server', change: { 'canary-180m-flash': { state: 'ready', active: true } } });
  await expect(page.locator('#settingsContent')).toContainText('Bereit');
  await expect(row(page, 'canary-180m-flash')).not.toContainText('Aktiv');
  await expect(row(page, 'apple')).not.toContainText('Aktiv');
  await expect(page.locator('#settingsContent')).toContainText('Zurzeit wandelt dein Server die Aufnahmen um.');
  await expect(page.locator('#settingsContent')).not.toContainText('Deine Aufnahmen bleiben auf diesem Mac');
  await shot(page, 'server');
  // The list of places opens and closes with the motion of the app, also while a download goes on.
  await row(page, 'parakeet-ultra').getByRole('button', { name: 'Laden' }).click();
  await expect(row(page, 'parakeet-ultra').getByRole('progressbar')).toBeVisible();
  await page.locator('#settingsContent').getByRole('button', { name: 'Spracherkennung' }).click();
  const list = page.locator('.popover');
  await expect(list).toBeVisible();
  await set(page, 'parakeet-ultra', { state: 'checking', loaded: 740363168 });
  await page.waitForTimeout(2300); // the page asks every second: what it hears is not drawn under the open list
  await expect(list).toBeVisible();
  await expect(row(page, 'parakeet-ultra')).toHaveAttribute('data-state', 'loading');
  await shot(page, 'auswahl');
  await page.keyboard.press('Escape');
  await expect(list).toHaveCount(0);
  await expect(row(page, 'parakeet-ultra')).toContainText('Wird geprüft'); // and then it is
  await row(page, 'canary-180m-flash').getByRole('button', { name: 'Benutzen' }).click();
  await expect(row(page, 'canary-180m-flash')).toContainText('Aktiv');
  expect((await (await page.request.get('/api/settings')).json()).dictationOn).toBe('mac');
});

test('a failed download says why, and one without room cannot start', async ({ page }) => {
  await mac(page, { change: {
    'parakeet-ultra': { state: 'error', loaded: 500 * MB, error: 'Die Verbindung ist abgebrochen. Das Geladene bleibt erhalten.' },
    'cohere-transcribe-2': { fits: false, free: 3.1e9 },
  } });
  const ultra = row(page, 'parakeet-ultra');
  await expect(ultra.getByRole('alert')).toHaveText('Die Verbindung ist abgebrochen. Das Geladene bleibt erhalten.');
  const big = row(page, 'cohere-transcribe-2');
  await expect(big.getByRole('button', { name: 'Laden' })).toBeDisabled();
  await expect(big).toContainText('zu wenig Platz auf dem Mac (3,1 GB frei)');
  await shot(page, 'fehler');
  await ultra.getByRole('button', { name: 'Erneut versuchen' }).click();
  await expect(ultra.getByRole('progressbar')).toBeVisible();
});

test('the try shows the text and never asks the server', async ({ page }) => {
  let uploads = 0;
  await page.route('**/api/transcribe', route => { uploads++; return route.fulfill({ json: { text: 'Server' } }); });
  const errors = await mac(page, { change: { 'parakeet-ultra': { state: 'ready', active: true } } });
  const card = page.locator('[data-anchor="dictation-try"]');
  await card.getByRole('button', { name: 'Aufnehmen' }).click();
  await expect(card.getByRole('button', { name: 'Fertig' })).toBeVisible();
  await card.scrollIntoViewIfNeeded();
  await shot(page, 'probe-aufnahme');
  await card.getByRole('button', { name: 'Fertig' }).click();
  await expect(card).toContainText('Morgen um acht treffen wir uns am Bahnhof.');
  await expect(card).toContainText('Parakeet Ultra');
  await card.scrollIntoViewIfNeeded();
  await shot(page, 'probe-fertig');
  expect(await page.evaluate(() => window.__tracks.map(track => track.stopped))).toEqual([true]);
  // Leaving the page while it records ends the recording.
  await card.getByRole('button', { name: 'Nochmal' }).click();
  await expect(card.getByRole('button', { name: 'Fertig' })).toBeVisible();
  await page.locator('.st-nav [data-page="general"]').click();
  expect(await page.evaluate(() => window.__tracks.map(track => track.stopped))).toEqual([true, true]);
  expect((await calls(page)).filter(([what]) => what === 'transcribe')).toHaveLength(1);
  expect(uploads).toBe(0);
  expect(errors).toEqual([]);
});

test('when Apple stood in, the try says so', async ({ page }) => {
  await mac(page, { change: { 'parakeet-ultra': { state: 'ready', active: true } }, answer: { text: 'Hallo.', by: 'Apple', fallback: 'Parakeet Ultra hat nicht geantwortet. Apple hat übernommen.' } });
  const card = page.locator('[data-anchor="dictation-try"]');
  await card.getByRole('button', { name: 'Aufnehmen' }).click();
  await card.getByRole('button', { name: 'Fertig' }).click();
  await expect(card).toContainText('Apple hat übernommen.');
});

test('a model that is ready after the settings were closed brings the microphone into the chat', async ({ page }) => {
  // The server cannot dictate and nobody chose a place yet; "not chosen" cannot be stored again once it was.
  const change = (path, fields) => page.route(path, async route => {
    if (route.request().method() !== 'GET') return route.fallback();
    const answer = await route.fetch();
    return route.fulfill({ response: answer, json: { ...await answer.json(), ...fields } });
  });
  await change('**/api/settings', { dictationOn: null });
  await change('**/api/state', { speech: false });
  if (!(await (await page.request.get('/api/bots')).json()).length) await page.request.post('/api/bots', { data: { name: 'Orbi' } });
  const errors = await mac(page, { apple: 'absent', dictationOn: 'server' });
  const ultra = row(page, 'parakeet-ultra');
  await ultra.getByRole('button', { name: 'Laden' }).click();
  await expect(ultra.getByRole('progressbar')).toBeVisible();
  await page.locator('[data-close-settings]').click();
  await expect(page.locator('#settingsWindow.open')).toHaveCount(0);
  await expect(page.locator('#chatInput')).toBeEnabled();
  await expect(page.locator('#chatMic')).toBeHidden();
  await page.waitForTimeout(1500); // the last question of the closed page has passed
  await set(page, 'parakeet-ultra', { state: 'ready', active: true });
  await expect(page.locator('#chatMic')).toBeVisible({ timeout: 8000 });
  expect(errors).toEqual([]);
});

test('dark, English and a narrow window', async ({ page }) => {
  const errors = await mac(page, { language: 'en', theme: 'dark', apple: 'absent', change: { 'parakeet-ultra': { state: 'loading', loaded: 312 * MB } } });
  await expect(row(page, 'parakeet-ultra')).toContainText('Recommended');
  await expect(row(page, 'apple').getByRole('button', { name: 'Set up' })).toBeVisible();
  await expect(page.locator('#settingsContent')).not.toContainText(/Laden|Löschen|Sprachmodell/);
  await shot(page, 'dunkel-englisch');
  await page.setViewportSize({ width: 620, height: 900 });
  expect(await page.locator('#settingsContent').evaluate(element => element.scrollWidth <= element.clientWidth)).toBe(true);
  await shot(page, 'schmal');
  expect(errors).toEqual([]);
});

const serverSpeaks = (page, speaks) => page.route('**/api/state', async route => { const answer = await route.fetch(); const state = await answer.json(); await route.fulfill({ response: answer, json: { ...state, speech: speaks, can: { ...state.can, speech: true } } }); });
const chosenPlace = async page => (await (await page.request.get('/api/settings')).json()).dictationOn;

test('a model that finishes loading behind closed settings brings the microphone into the chat', async ({ page }) => {
  if (!(await (await page.request.get('/api/bots')).json()).length) await page.request.post('/api/bots', { data: { name: 'Orbi' } });
  await serverSpeaks(page, false);
  await mac(page, { apple: 'absent', dictationOn: 'server' });
  await row(page, 'parakeet-ultra').getByRole('button', { name: 'Laden' }).click();
  await expect(row(page, 'parakeet-ultra').getByRole('progressbar')).toBeVisible();
  await page.locator('#settingsWindow [data-close-settings]').click();
  await expect(page.locator('#chatMic')).toBeHidden();
  await page.waitForTimeout(1500); // the question that was still on its way from the open page is answered
  await set(page, 'parakeet-ultra', { state: 'ready', active: true });
  await expect(page.locator('#chatMic')).toBeVisible({ timeout: 8000 });
});

test('a window loaded anew while a model loads still learns when it is done', async ({ page }) => {
  if (!(await (await page.request.get('/api/bots')).json()).length) await page.request.post('/api/bots', { data: { name: 'Orbi' } });
  await serverSpeaks(page, false);
  await mac(page, { apple: 'absent', dictationOn: 'server', change: { 'parakeet-ultra': { state: 'loading', loaded: 312 * MB } } });
  await page.locator('#settingsWindow [data-close-settings]').click();
  await page.reload();
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(page.locator('#chatMic')).toBeHidden();
  await page.waitForTimeout(1500); // the first question of the chat is answered
  await set(page, 'parakeet-ultra', { state: 'ready', active: true });
  await expect(page.locator('#chatMic')).toBeVisible({ timeout: 8000 });
});

test('"Benutzen" and "Ausschalten" show at once while another model loads', async ({ page }) => {
  await mac(page, { change: { 'parakeet-ultra': { state: 'loading', loaded: 312 * MB }, 'canary-180m-flash': { state: 'ready' } } });
  const canary = row(page, 'canary-180m-flash'), apple = row(page, 'apple');
  await canary.getByRole('button', { name: 'Benutzen' }).click();
  await expect(canary).toContainText('Aktiv');
  await expect(page.locator('.dm-now')).toHaveText('Du diktierst mit Canary 180M Flash');
  await apple.getByRole('button', { name: 'Ausschalten' }).click();
  await page.locator('.modal.open').getByRole('button', { name: 'Ausschalten' }).click();
  await expect(apple.getByRole('button', { name: 'Einrichten' })).toBeVisible();
  await expect(row(page, 'parakeet-ultra').getByRole('progressbar')).toBeVisible();
});

test('a repaint keeps the place the page is scrolled to, and every page keeps its own', async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 500 });
  await mac(page);
  const scroll = page.locator('#settingsWindow .st-scroll'), top = () => scroll.evaluate(element => element.scrollTop);
  const big = row(page, 'cohere-transcribe-2');
  await page.waitForTimeout(300); // the page stands
  await big.getByRole('button', { name: 'Laden' }).scrollIntoViewIfNeeded();
  const before = await top();
  expect(before).toBeGreaterThan(0);
  await big.getByRole('button', { name: 'Laden' }).click();
  await expect(big.getByRole('progressbar')).toBeVisible();
  expect(Math.abs(await top() - before)).toBeLessThan(2);
  await page.locator('.st-nav [data-page="general"]').click();
  await expect.poll(top).toBe(0);
  await page.locator('.st-nav [data-page="dictation"]').click();
  await expect.poll(async () => Math.abs(await top() - before)).toBeLessThan(2);
});

test('the page "Mac" is not drawn anew while only the numbers of a download change', async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 360 });
  await mac(page, { change: { 'parakeet-ultra': { state: 'loading', loaded: 312 * MB } } });
  await page.locator('.st-nav [data-page="workspace"]').click();
  const scroll = page.locator('#settingsWindow .st-scroll'), title = page.locator('#settingsContent .st-title');
  await page.waitForTimeout(1500); // the page and its permissions stand
  await scroll.evaluate(element => { element.scrollTop = 40; });
  await title.evaluate(element => { element.dataset.same = '1'; });
  await set(page, 'parakeet-ultra', { loaded: 400 * MB });
  await page.waitForTimeout(2500);
  await expect(title).toHaveAttribute('data-same', '1');
  expect(await scroll.evaluate(element => element.scrollTop)).toBe(40);
});

test('an action that fails far down brings the page up to its reason', async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 500 });
  await mac(page, { change: { 'canary-180m-flash': { state: 'ready' } } });
  await page.evaluate(() => {
    const { invoke } = window.__TAURI__.core;
    window.__TAURI__.core.invoke = async (command, args) => { if (command === 'dictation_model') throw 'Das Modell lässt sich nicht öffnen.'; return invoke(command, args); };
  });
  await page.waitForTimeout(300); // the page stands
  const scroll = page.locator('#settingsWindow .st-scroll'), use = row(page, 'canary-180m-flash').getByRole('button', { name: 'Benutzen' });
  const band = page.locator('#settingsContent > .st-error');
  for (let again = 0; again < 2; again++) {
    await scroll.evaluate(element => { element.scrollTop = 200; });
    await use.click();
    await expect.poll(() => scroll.evaluate(element => element.scrollTop)).toBe(0);
    await expect(band).toContainText('Das Modell lässt sich nicht öffnen.');
    await expect(band).toBeInViewport();
  }
});

test('Apple is followed to the end of its setup while another model is in use', async ({ page }) => {
  await mac(page, { apple: 'installing', change: { 'parakeet-ultra': { state: 'ready', active: true } } });
  const apple = row(page, 'apple');
  await expect(apple.getByRole('button', { name: 'Wird eingerichtet' })).toBeDisabled();
  await page.evaluate(() => { window.__mac.apple = 'ready'; });
  await expect(apple.getByRole('button', { name: 'Ausschalten' })).toBeVisible({ timeout: 8000 });
});

test('setting up Apple leaves dictation on the server until "Benutzen"', async ({ page }) => {
  await serverSpeaks(page, true);
  await mac(page, { apple: 'absent', dictationOn: 'server' });
  await expect(page.locator('#settingsContent')).toContainText('Bereit');
  const apple = row(page, 'apple');
  await apple.getByRole('button', { name: 'Einrichten' }).click();
  await expect(apple.getByRole('button', { name: 'Benutzen' })).toBeVisible();
  expect(await chosenPlace(page)).toBe('server');
  await apple.getByRole('button', { name: 'Benutzen' }).click();
  await expect.poll(() => chosenPlace(page)).toBe('mac');
});

test('without speech on the server, setting up Apple chooses this Mac', async ({ page }) => {
  await serverSpeaks(page, false);
  await mac(page, { apple: 'absent', dictationOn: 'server' });
  await row(page, 'apple').getByRole('button', { name: 'Einrichten' }).click();
  await expect.poll(() => chosenPlace(page)).toBe('mac');
});

test('a double click on the round button starts the try and does not end it at once, and a held Enter neither', async ({ page }) => {
  await mac(page);
  const mic = page.locator('.dm-mic'), box = await mic.boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.up();
  await expect(mic).toHaveAccessibleName('Fertig'); // the slow double click of a hurried hand: it records by now
  await page.mouse.down({ clickCount: 2 });
  await page.mouse.up({ clickCount: 2 });
  await page.waitForTimeout(300);
  await expect(mic).toHaveAccessibleName('Fertig');
  expect(await calls(page)).toEqual([]);
  await mic.click(); // an own click ends it
  await expect(page.locator('.dm-heard')).toHaveText('Morgen um acht treffen wir uns am Bahnhof.');
  await mic.focus();
  await page.keyboard.down('Enter');
  await expect(mic).toHaveAccessibleName('Fertig');
  await page.keyboard.down('Enter'); // the same key, still held
  await page.waitForTimeout(300);
  await page.keyboard.up('Enter');
  await expect(mic).toHaveAccessibleName('Fertig');
  expect((await calls(page)).filter(([what]) => what === 'transcribe')).toHaveLength(1);
});

test('the questions before Apple is turned off and a model is deleted say what is left to dictate with', async ({ page }) => {
  const canary = { 'canary-180m-flash': { state: 'ready', active: true } };
  await mac(page, { change: canary });
  const dialog = page.locator('.modal.open');
  await row(page, 'apple').getByRole('button', { name: 'Ausschalten' }).click();
  await expect(dialog).toContainText('Apple-Spracherkennung ausschalten?');
  await expect(dialog).toContainText('Du diktierst weiter mit Canary 180M Flash.');
  await expect(dialog.getByRole('button', { name: 'Ausschalten' })).toBeVisible();
  await dialog.getByRole('button', { name: 'Abbrechen' }).click();
  await expect(dialog).toHaveCount(0);
  await mac(page, { change: canary, apple: 'absent' });
  await row(page, 'canary-180m-flash').getByRole('button', { name: 'Löschen' }).click();
  await expect(dialog).toContainText('Danach kannst du hier nicht mehr diktieren');
  await expect(dialog).not.toContainText('Danach diktierst du mit Apple');
});
