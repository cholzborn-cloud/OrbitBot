import { expect, test } from '@playwright/test';

// What the user typed, chose or spoke must not get lost, and the chat must not show an old state: a late answer of the
// server, a change of the chat, a second window, a failed read, a hanging connection. Messages are mocked.
let me, bea;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, language: 'de' } });
  const read = async () => (await request.get('/api/bots')).json();
  const bots = await read();
  for (const name of ['Orbi', 'Bea']) if (!bots.some(bot => bot.name === name)) await request.post('/api/bots', { data: { name } });
  [me, bea] = ['Orbi', 'Bea'].map(name => bots.find(bot => bot.name === name));
  if (!me || !bea) { const all = await read(); me = all.find(bot => bot.name === 'Orbi'); bea = all.find(bot => bot.name === 'Bea'); }
});

const at = Date.now() - 60_000;
const row = (id, extra) => ({ id, botId: me.id, role: 'bot', text: '', at, status: 'done', ...extra });
/** Opens the chat of Orbi with `list`; Bea's chat holds one message. The live stream is pushed into by the test. */
async function open(page, list, { open: opens = false } = {}) {
  await page.addInitScript(opens => { window.EventSource = class { constructor() { window.__stream = this; if (opens) setTimeout(() => this.onopen?.()); } close() {} }; }, opens);
  const serve = (bot, rows) => page.route(url => url.pathname === `/api/bots/${bot.id}/messages` && !url.search, route => route.request().method() === 'GET' ? route.fulfill({ json: rows() }) : route.continue());
  await serve(me, () => list);
  await serve(bea, () => [{ id: 901, botId: bea.id, role: 'bot', text: 'Hier ist Bea.', at, status: 'done' }]);
  await page.goto(`/#bot=${me.id}`);
  await expect(page.locator('#chatColumn [data-message-id]').first()).toBeVisible();
}
const push = (page, value) => page.evaluate(value => window.__stream.onmessage({ data: JSON.stringify(value), lastEventId: '' }), value);
const show = async (page, bot, text) => { await page.evaluate(id => { location.hash = `bot=${id}`; }, bot.id); await expect(page.locator('#chatColumn')).toContainText(text); };
const settings = (page, name) => page.evaluate(name => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: name }, cancelable: true })), name);

/** The server's answer to a reaction waits until the test lets it go. */
async function slowReaction(page) {
  let release, asked;
  const gate = new Promise(resolve => { release = resolve; }), request = new Promise(resolve => { asked = resolve; });
  await page.route('**/api/messages/11/reactions', async route => { asked(); await gate; return route.fulfill({ json: { reactions: [{ emoji: '👍', count: 1, me: true }] } }); });
  await page.locator('#chatColumn [data-message-id="11"] .chat-bubble').first().click({ button: 'right' });
  await page.locator('[data-menu-reaction="👍"]').click();
  await request;
  return release;
}

test('a reaction on an interim text does not bring it back once the answer took its place', async ({ page }) => {
  await open(page, [row(11, { text: 'Ich schaue kurz nach.', msgKind: 'interim' })]);
  const release = await slowReaction(page);
  await push(page, { type: 'message', message: row(11, { text: 'Fertig, es sind 14 Grad.', msgKind: 'final' }), bot: { id: me.id, working: false } });
  await expect(page.locator('#chatColumn')).toContainText('14 Grad');
  release();
  await expect(page.locator('#chatColumn [data-message-id="11"] [data-reaction="👍"]')).toBeVisible();
  await expect(page.locator('#chatColumn')).toContainText('14 Grad');
});

test('a reaction that is answered late stays out of the chat shown by then', async ({ page }) => {
  await open(page, [row(11, { text: 'Nur im Chat von Orbi.' })]);
  const release = await slowReaction(page);
  await show(page, bea, 'Hier ist Bea.');
  const answered = page.waitForResponse('**/api/messages/11/reactions');
  release();
  await answered;
  await page.waitForTimeout(300);
  await expect(page.locator('#chatColumn')).not.toContainText('Nur im Chat von Orbi.');
});

const mail = extra => ({ kind: 'draft', status: 'draft', channel: 'email', recipients: ['alt@example.org'], cc: [], subject: 'Hallo', body: 'Text', options: [], ...extra });
test('a changed recipient of a mail draft survives a change of the chat and a reload, and is the one it is sent to', async ({ page }) => {
  const list = [row(21, { card: mail() })], sent = [];
  await open(page, list);
  await page.route('**/api/drafts/21', route => { sent.push(route.request().postDataJSON()); return route.fulfill({ json: list[0] }); });
  await page.route('**/api/drafts/21/send', route => route.fulfill({ json: row(21, { card: mail({ status: 'sent', recipients: ['neu@example.org'] }) }) }));
  const field = key => page.locator(`.chat-card.draft [data-df="${key}"]`);
  await field('recipients').fill('neu@example.org');
  await page.locator('[data-draft-menu]').click();
  await page.getByRole('menuitem', { name: 'Bcc hinzufügen' }).click();
  await field('bcc').fill('chef@example.org');
  await show(page, bea, 'Hier ist Bea.');
  await page.evaluate(id => { location.hash = `bot=${id}`; }, me.id);
  await expect(field('recipients')).toHaveValue('neu@example.org');
  await expect(field('bcc')).toHaveValue('chef@example.org');
  await page.reload();
  await expect(field('recipients')).toHaveValue('neu@example.org');
  await expect(field('bcc')).toHaveValue('chef@example.org');
  await page.locator('[data-draft="send"]').click();
  await expect(page.locator('.chat-card.draft.done')).toBeVisible();
  expect(sent.at(-1)).toMatchObject({ recipients: ['neu@example.org'], bcc: ['chef@example.org'] });
  expect(await page.evaluate(() => localStorage.getItem('chat-mail-entwuerfe'))).toBeNull();
});

test('a draft that has another recipient by now shows that one, not an older edit', async ({ page }) => {
  const list = [row(22, { card: mail() })];
  await open(page, list);
  const field = page.locator('.chat-card.draft [data-df="recipients"]');
  await field.fill('neu@example.org');
  await show(page, bea, 'Hier ist Bea.');
  await push(page, { type: 'message', message: row(22, { card: mail({ recipients: ['vom-server@example.org'] }) }), bot: { id: me.id } });
  await page.evaluate(id => { location.hash = `bot=${id}`; }, me.id);
  await expect(field).toHaveValue('vom-server@example.org');
});

test('a pasted text that is too long for one message goes along whole as a file; a typed one says so and stays', async ({ page }) => {
  await open(page, [row(31, { text: 'Schick mir das Protokoll.' })]);
  const text = 'Zeile mit Ümlaut\n'.repeat(6000), uploads = [];
  await page.route(`**/api/bots/${me.id}/attachments?*`, route => route.fulfill({ json: { id: 'lang1', name: 'Eingefügter Text.txt', size: 9, mediaType: 'text/plain' } }));
  const input = page.locator('#chatInput');
  // WebKit does not hand a sent file to the test, so the page itself keeps what it sends.
  await page.exposeFunction('sentFile', text => { uploads.push(text); });
  await page.evaluate(() => {
    const send = XMLHttpRequest.prototype.send, get = window.fetch;
    XMLHttpRequest.prototype.send = function (body) { if (body instanceof Blob) body.text().then(window.sentFile); return send.call(this, body); };
    window.fetch = (url, options) => { if (options?.body instanceof Blob) options.body.text().then(window.sentFile); return get(url, options); };
  });
  await input.evaluate((field, text) => {
    const data = new DataTransfer(); data.setData('text/plain', text);
    field.focus(); field.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
  }, text);
  await expect(page.locator('#chatAttachments')).toContainText('Eingefügter Text');
  await expect.poll(() => uploads).toEqual([text]);
  await input.fill('x'.repeat(100_001));
  await input.press('Enter');
  await expect(page.locator('#chatError')).toContainText('Der Text ist zu lang für eine Nachricht');
  expect(await input.evaluate(field => field.value.length)).toBe(100_001);
  await input.fill('');
});

test('shared instructions saved in another window: shown without a draft, named beside one', async ({ page, request }) => {
  await request.put('/api/instructions', { data: { text: 'Eins' } });
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await settings(page, 'profile');
  const area = page.locator('[data-instructions]'), note = page.locator('[data-instructions-elsewhere]');
  await expect(area).toHaveValue('Eins');
  await area.focus();
  await request.put('/api/instructions', { data: { text: 'Zwei' } });
  await expect(area).toHaveValue('Zwei');
  await expect(area).toBeFocused();
  await area.fill('Mein Entwurf');
  await expect(note).toHaveCount(0);
  await request.put('/api/instructions', { data: { text: 'Drei' } });
  await expect(note).toContainText('In einem anderen Fenster geändert');
  await expect(area).toHaveValue('Mein Entwurf');
  await page.locator('[data-action="save-instructions"]').click();
  await expect(note).toHaveCount(0);
  await expect.poll(async () => (await (await request.get('/api/instructions')).json()).text).toBe('Mein Entwurf');
  await request.put('/api/instructions', { data: { text: '' } });
});

test('a number of Orbis at once that could not be saved is said after the settings were closed', async ({ page }) => {
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.route('**/api/settings', route => route.request().method() === 'PUT' ? route.fulfill({ status: 500, json: { error: 'kaputt', code: 'internal' } }) : route.continue());
  await settings(page, 'general');
  await page.locator('[data-anchor="runs"]').getByRole('button', { name: /^Erhöhen/ }).click();
  await page.keyboard.press('Escape');
  await expect(page.locator('.toast').filter({ hasText: 'Nicht gespeichert.' })).toBeVisible();
});

test('a dictation whose answer never comes can be cancelled, and the recording stays', async ({ page }) => {
  await page.addInitScript(() => {
    Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: { getUserMedia: async () => ({ getTracks: () => [{ stop() {} }] }) } });
    window.MediaRecorder = class {
      constructor() { this.state = 'inactive'; this.mimeType = 'audio/webm'; }
      start() { this.state = 'recording'; }
      stop() { this.state = 'inactive'; this.ondataavailable?.({ data: new Blob(['ton'.repeat(2000)], { type: 'audio/webm' }) }); this.onstop?.(); }
    };
  });
  await page.route('**/api/state', async route => { const response = await route.fetch(); return route.fulfill({ response, json: { ...await response.json(), speech: true } }); });
  let calls = 0;
  await page.route('**/api/transcribe', route => (++calls === 1 ? undefined : route.fulfill({ json: { text: 'Guten Morgen' } })));
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.waitForTimeout(500); // the first resync brought the stubbed state
  await page.locator('#chatMic').click();
  await page.waitForTimeout(700);
  await page.locator('[data-dictation-ok]').click();
  await expect(page.locator('#chatForm')).toHaveClass(/dictation-working/);
  await page.getByRole('button', { name: 'Umwandeln abbrechen' }).click();
  await expect(page.locator('#chatError')).toContainText('Deine Aufnahme ist noch da.');
  await expect(page.locator('#chatForm')).not.toHaveClass(/dictation/);
  await page.locator('[data-dictation-again]').click();
  await expect(page.locator('#chatInput')).toHaveValue('Guten Morgen');
  await page.locator('#chatInput').fill('');
});

test('a chat whose resync failed reads what it missed by itself', async ({ page }) => {
  const list = [row(41, { text: 'Vor der Lücke.' })];
  await open(page, list);
  await page.waitForTimeout(300);
  let fail = true;
  await page.route(url => url.pathname === `/api/bots/${me.id}/messages` && !url.search, route => { if (!fail) return route.fallback(); fail = false; return route.fulfill({ status: 503, json: {} }); });
  list.push(row(42, { text: 'In der Lücke gesagt.' }));
  await page.evaluate(() => window.dispatchEvent(new Event('orbit:resync')));
  await expect.poll(() => fail).toBe(false);
  await expect(page.locator('#chatColumn')).toContainText('In der Lücke gesagt.', { timeout: 8000 });
});

test('one broken event does not hold up the messages after it', async ({ page }) => {
  await open(page, [row(51, { text: 'Anfang.' })]);
  await page.evaluate(() => {
    const set = Map.prototype.set;
    Map.prototype.set = function (key, value) { if (value?.text === 'KAPUTT') throw new Error('broken event'); return set.call(this, key, value); };
  });
  for (const [id, text] of [[52, 'Erste.'], [53, 'KAPUTT'], [54, 'Danach.']]) await push(page, { type: 'message', message: row(id, { text, at: Date.now() }), bot: { id: me.id, working: true } });
  await expect(page.locator('#chatColumn')).toContainText('Danach.');
});

test('the first lines of a text file are read again after a failed try', async ({ page, request }) => {
  const file = await (await request.post(`/api/bots/${me.id}/attachments?name=notiz.txt`, { data: Buffer.from('Erste Zeile der Notiz'), headers: { 'Content-Type': 'text/plain' } })).json();
  let reads = 0;
  await page.route(`**/api/attachments/${file.id}`, route => (route.request().headers().range === 'bytes=0-4095' && ++reads === 1 ? route.fulfill({ status: 503, body: '' }) : route.continue()));
  await open(page, [row(61, { text: 'Hier ist sie.', attachments: [{ id: file.id, name: 'notiz.txt', size: 21, mediaType: 'text/plain' }] })]);
  await expect.poll(() => reads).toBe(1);
  await page.waitForTimeout(10_500);
  await show(page, bea, 'Hier ist Bea.');
  await page.evaluate(id => { location.hash = `bot=${id}`; }, me.id);
  await expect(page.locator(`pre[data-snippet="${file.id}"]`)).toContainText('Erste Zeile der Notiz');
});

test.describe('after the clocks went forward', () => {
  test.use({ timezoneId: 'Europe/Berlin' });
  test('Sunday is yesterday on Monday at 0:30', async ({ page }) => {
    await page.clock.setFixedTime(new Date('2027-03-29T00:30:00+02:00'));
    await open(page, [row(71, { text: 'Samstag.', at: Date.parse('2027-03-27T12:00:00+01:00') }), row(72, { text: 'Sonntag.', at: Date.parse('2027-03-28T12:00:00+02:00') })]);
    await expect(page.locator('#chatColumn')).toContainText('27. März');
    await expect(page.locator('#chatColumn')).toContainText('Gestern');
    await expect(page.locator('#chatColumn')).not.toContainText('28. März');
  });
});

// The page was closed while the user had the screen: the Orbi stays paused, and the chat and the sidebar say so.
test('an Orbi still taken over after the page was opened again shows as paused, with a button to go on', async ({ page, request }) => {
  await request.post(`/api/bots/${bea.id}/takeover`, { data: { on: true } });
  await page.goto(`/#bot=${bea.id}`);
  await expect(page.locator('#sidebar, .sidebar').first()).toContainText('Pausiert');
  const go = page.getByRole('button', { name: 'Bea ist pausiert. Fortsetzen' });
  await expect(go).toBeVisible();
  await go.click();
  await expect(go).toHaveCount(0);
  const now = (await (await request.get('/api/bots')).json()).find(bot => bot.id === bea.id);
  expect([!!now.paused, !!now.takeover]).toEqual([false, false]);
});
