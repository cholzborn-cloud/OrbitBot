import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { motionDone } from './helpers.js';

// Dictation, notifications, the sound, the search and the vault: what used to get lost without a word. The microphone, the
// Mac app and the server's failures are stand-ins. With SHOTS_DIR set the spec saves screenshots.

const NAME = 'E2E Sprachweg';
let bot;

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, theme: 'light', language: 'de', sound: false, notifications: { enabled: true, direct: true, group: true, routine: true, approval: true } } });
  for (const old of await (await request.get('/api/bots')).json()) if (old.name === NAME) await request.delete(`/api/bots/${old.id}`);
  bot = await (await request.post('/api/bots', { data: { name: NAME } })).json();
});
test.afterAll(async ({ request }) => {
  await request.put('/api/settings', { data: { theme: 'light', sound: false } });
  if (bot) await request.delete(`/api/bots/${bot.id}`);
});

const settings = (page, name) => page.evaluate(target => { window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: target }, cancelable: true })); }, name);
const shot = (page, name) => process.env.SHOTS_DIR ? page.screenshot({ path: join(process.env.SHOTS_DIR, `${name}.png`) }) : null;
async function start(page) {
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(page.locator('#chatName')).toHaveText(NAME);
}
async function look(page, request, theme) {
  await request.put('/api/settings', { data: { theme } });
  await page.emulateMedia({ colorScheme: theme });
}

// ---------------------------------------------------------------- dictation
async function microphone(page, refusal = '') {
  await page.addInitScript(refusal => {
    const getUserMedia = async () => { if (refusal) throw new DOMException('x', refusal); return { getTracks: () => [{ stop() {} }] }; };
    Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: { getUserMedia } });
    window.MediaRecorder = class {
      constructor() { this.state = 'inactive'; this.mimeType = 'audio/webm'; }
      start() { this.state = 'recording'; }
      stop() { this.state = 'inactive'; this.ondataavailable?.({ data: new Blob(['gesprochen']) }); this.onstop?.(); }
    };
  }, refusal);
  await page.route('**/api/state', async route => {
    const response = await route.fetch();
    return route.fulfill({ response, json: { ...await response.json(), speech: true } });
  });
}
async function speak(page) {
  await page.waitForTimeout(500); // the first resync brought the stubbed state
  await page.locator('#chatMic').click();
  await page.locator('[data-dictation-ok]').click();
}

for (const theme of ['light', 'dark']) test(`${theme}: a dictation that could not be turned into text stays and works at the second try`, async ({ page, request }) => {
  await look(page, request, theme);
  await microphone(page);
  const heard = [];
  await page.route('**/api/transcribe', route => { heard.push(route.request().postData()); return heard.length < 2 ? route.abort() : route.fulfill({ json: { text: 'Guten Morgen' } }); });
  await start(page);
  await speak(page);
  const line = page.locator('#chatError');
  await expect(line).toContainText('Deine Aufnahme ist noch da.');
  await motionDone(page);
  await shot(page, `diktat-${theme}`);
  await page.waitForTimeout(6500); // other lines go by themselves, this one does not
  await expect(line).toBeVisible();
  await line.getByRole('button', { name: 'Nochmal versuchen' }).click();
  await expect(page.locator('#chatInput')).toHaveValue('Guten Morgen');
  await expect(line).toBeHidden();
  expect(heard.length).toBe(2);
  await page.locator('#chatInput').fill('');
});

test('a dictation that failed can be thrown away', async ({ page }) => {
  await microphone(page);
  await page.route('**/api/transcribe', route => route.fulfill({ status: 500, json: { error: 'kaputt', code: 'internal' } }));
  await start(page);
  await speak(page);
  await page.locator('#chatError').getByRole('button', { name: 'Verwerfen' }).click();
  await expect(page.locator('#chatError')).toBeHidden();
});

for (const [name, says] of [['NotFoundError', 'Es ist kein Mikrofon da'], ['NotReadableError', 'Vielleicht verwendet es eine andere App'], ['NotAllowedError', 'darf das Mikrofon nicht nutzen']]) {
  test(`microphone: ${name} names its own cause`, async ({ page }) => {
    await microphone(page, name);
    await start(page);
    await page.waitForTimeout(500);
    await page.locator('#chatMic').click();
    await expect(page.locator('#toast')).toContainText(says);
  });
}

// ---------------------------------------------------------------- notifications and the sound
/** A Mac app whose notification permission is `answer`; `window.calls` lists what the page asked of it. */
async function macApp(page, answer) {
  await page.addInitScript(answer => {
    window.calls = []; window.answer = answer; window.focused = true;
    document.hasFocus = () => window.focused;
    window.__TAURI__ = { core: { invoke: async (command, args) => {
      window.calls.push([command, args]);
      if (command === 'permission_status') return { screen: true, input: true, notifications: window.answer, microphone: true, fullDisk: true };
      if (command === 'request_permission') { window.answer = true; return { asked: true }; }
      return null;
    } }, event: { listen: async () => () => {} } };
  }, answer);
}
/** Sends the page an event as the server's stream does. */
async function stream(page) {
  await page.addInitScript(() => {
    const Source = window.EventSource;
    window.EventSource = class extends Source { constructor(...args) { super(...args); window.source = this; } };
  });
  return event => page.evaluate(event => {
    const message = new MessageEvent('message', { data: JSON.stringify(event) });
    window.source.dispatchEvent(message);
  }, event);
}
const notified = page => page.evaluate(() => window.calls.filter(([command]) => command === 'notify').map(([, args]) => args.body));

test('no notification for a message read here before, for an interim word, and direct and group numbers stay apart', async ({ page }) => {
  await macApp(page, true);
  const send = await stream(page);
  await start(page);
  const said = (id, text, more = {}) => ({ type: 'message', message: { id, botId: bot.id, role: 'bot', text, at: Date.now(), status: 'done', ...more } });
  await send(said(900001, 'Schon gelesen'));
  await page.evaluate(() => { window.focused = false; });
  await send(said(900001, 'Schon gelesen', { steps: 3 }));
  await send(said(900002, 'Ich schaue gerade nach', { msgKind: 'interim' }));
  await page.waitForTimeout(200);
  expect(await notified(page)).toEqual([]);
  await send(said(900002, 'Hier ist die Antwort', { msgKind: 'final' }));
  await send({ type: 'groupMessage', message: { id: 900001, groupId: 'g1', sender: bot.id, text: 'Aus der Gruppe', at: Date.now() } });
  await expect.poll(() => notified(page)).toEqual(['Hier ist die Antwort', 'Aus der Gruppe']);
});

test('switching notifications on asks macOS once', async ({ page, request }) => {
  await request.put('/api/settings', { data: { notifications: { enabled: false, direct: false, group: false, routine: false, approval: false } } });
  await macApp(page, null);
  await start(page);
  await settings(page, 'general');
  await page.locator('[data-toggle="notify"]').evaluate(input => { input.click(); });
  await expect.poll(() => page.evaluate(() => window.calls.filter(([command]) => command === 'request_permission').map(([, args]) => args.kind))).toEqual(['notifications']);
  await expect(page.locator('#settingsContent')).not.toContainText('In macOS nicht erlaubt');
});

test('the one switch sets every notification and the sound together, on and off', async ({ page, request }) => {
  await request.put('/api/settings', { data: { sound: false, notifications: { enabled: false, direct: false, group: false, routine: false, approval: false } } });
  await macApp(page, true);
  const puts = [];
  page.on('request', sent => { if (sent.method() === 'PUT' && sent.url().endsWith('/api/settings')) puts.push(sent.postDataJSON()); });
  await start(page);
  await settings(page, 'general');
  const flip = key => page.locator(`[data-toggle="${key}"]`).evaluate(input => { input.click(); });
  const saved = async () => (await (await request.get('/api/settings')).json());
  await flip('notify');
  await expect.poll(async () => { const s = await saved(); return [s.sound, ...['enabled', 'direct', 'group', 'routine', 'approval'].map(key => s.notifications[key])]; }).toEqual([true, true, true, true, true, true]);
  await flip('notify');
  await expect.poll(async () => { const s = await saved(); return [s.sound, ...['enabled', 'direct', 'group', 'routine', 'approval'].map(key => s.notifications[key])]; }).toEqual([false, false, false, false, false, false]);
  await flip('native.openAtLogin');
  await expect.poll(() => page.evaluate(() => window.calls.some(([command]) => command === 'set_open_at_login'))).toBe(true);
  await page.waitForTimeout(300);
  expect(puts.flatMap(put => Object.keys(put)).filter(key => key.includes('.'))).toEqual([]); // no switch is also sent under its own name
  expect(puts.filter(put => put.notifications).length).toBe(2);
  await expect(page.locator('.st-error, #settingsContent .error')).toHaveCount(0);
});

test('the hint about macOS goes by itself once macOS allows notifications', async ({ page, request }) => {
  await request.put('/api/settings', { data: { notifications: { enabled: true, direct: true, group: true, routine: true, approval: true } } });
  await macApp(page, null);
  await page.addInitScript(() => { const invoke = window.__TAURI__.core.invoke; window.__TAURI__.core.invoke = (command, args) => { if (command !== 'request_permission') return invoke(command, args); window.calls.push([command, args]); return Promise.resolve({ granted: null, asked: true }); }; });
  await start(page);
  await settings(page, 'general');
  const hint = page.locator('#settingsContent [data-permission="notifications"]');
  await hint.click(); // macOS shows its own prompt: no window loses or gets the focus
  await expect.poll(() => page.evaluate(() => window.calls.filter(([command]) => command === 'request_permission').length)).toBe(1);
  await page.waitForTimeout(300);
  await expect(hint).toBeVisible();
  await page.evaluate(() => { window.answer = true; });
  await expect(hint).toHaveCount(0, { timeout: 8000 });
});

for (const theme of ['light', 'dark']) test(`${theme}: the settings say that macOS lets no notification through`, async ({ page, request }) => {
  await look(page, request, theme);
  await request.put('/api/settings', { data: { notifications: { enabled: true, direct: true, group: true, routine: true, approval: true } } });
  await macApp(page, false);
  await start(page);
  await settings(page, 'general');
  const row = page.locator('#settingsContent [data-permission="notifications"]');
  await expect(row).toBeVisible();
  await expect(page.locator('#settingsContent')).toContainText('In macOS nicht erlaubt');
  await row.scrollIntoViewIfNeeded();
  await motionDone(page);
  await shot(page, `mitteilungen-${theme}`);
  await row.click();
  await expect.poll(() => page.evaluate(() => window.calls.some(([command]) => command === 'open_permission_settings'))).toBe(true);
});

test('the sound comes for a card that waits and in a group, not for how a group shares out work', async ({ page, request }) => {
  await request.put('/api/settings', { data: { sound: true } });
  await page.addInitScript(() => {
    window.rings = 0;
    const start = OscillatorNode.prototype.start;
    let last = 0;
    OscillatorNode.prototype.start = function (...args) { const now = performance.now(); if (now - last > 50) window.rings++; last = now; return start.apply(this, args); };
  });
  const send = await stream(page);
  await start(page);
  await page.evaluate(() => { document.hasFocus = () => false; });
  await page.locator('#chatInput').click(); // the browser wants a click before it plays anything
  const rings = () => page.evaluate(() => window.rings);
  const step = async (event, count) => { await send(event); await page.waitForTimeout(250); expect(await rings()).toBe(count); };
  await step({ type: 'message', message: { id: 910001, botId: bot.id, role: 'bot', text: '', at: Date.now(), card: { kind: 'payCard', status: 'pending', shop: 'Shop' } } }, 1);
  await step({ type: 'message', message: { id: 910002, botId: bot.id, role: 'bot', text: '', at: Date.now(), card: { kind: 'line', title: 'Notiz' } } }, 1);
  await step({ type: 'groupMessage', message: { id: 910001, groupId: 'g1', sender: bot.id, text: 'Hallo', at: Date.now() } }, 2);
  await step({ type: 'groupMessage', message: { id: 910003, groupId: 'g1', sender: bot.id, text: '', msgKind: 'route', at: Date.now() } }, 2);
  await request.put('/api/settings', { data: { sound: false } });
});

// ---------------------------------------------------------------- search
for (const theme of ['light', 'dark']) test(`${theme}: the search offers more messages and keeps the shown ones`, async ({ page, request }) => {
  await look(page, request, theme);
  const limits = [];
  await page.route(/\/api\/search\?/, route => {
    const limit = Number(new URL(route.request().url()).searchParams.get('limit'));
    limits.push(limit);
    const hits = Array.from({ length: Math.min(limit, 30) }, (_, i) => ({ kind: 'message', chatType: 'bot', chatId: bot.id, message: { id: 5000 - i, botId: bot.id, role: 'user', text: `Rechnung ${i + 1}`, at: Date.now() - i * 1000 } }));
    return route.fulfill({ json: { hits } });
  });
  await start(page);
  await page.locator('#openSearch').click();
  await page.locator('#globalSearchInput').fill('rechnung');
  const hits = page.locator('.search-hit', { hasText: /Rechnung \d/ }), more = page.locator('.search-hit', { hasText: 'Mehr Nachrichten anzeigen' });
  await expect(hits).toHaveCount(12);
  await more.scrollIntoViewIfNeeded();
  await motionDone(page);
  await shot(page, `suche-${theme}`);
  await more.click();
  await expect(hits).toHaveCount(30);
  await expect(more).toHaveCount(0);
  await expect(page.locator('#globalSearchInput')).toHaveValue('rechnung');
  expect(limits).toEqual([12, 52]);
});

test('search: a longer list that does not come says so and keeps the shown messages', async ({ page }) => {
  await page.route(/\/api\/search\?/, route => {
    const limit = Number(new URL(route.request().url()).searchParams.get('limit'));
    if (limit > 12) return route.fulfill({ status: 500, json: { error: 'kaputt', code: 'internal' } });
    return route.fulfill({ json: { hits: Array.from({ length: limit }, (_, i) => ({ kind: 'message', chatType: 'bot', chatId: bot.id, message: { id: 5000 - i, botId: bot.id, role: 'user', text: `Rechnung ${i + 1}`, at: Date.now() - i * 1000 } })) } });
  });
  await start(page);
  await page.locator('#openSearch').click();
  await page.locator('#globalSearchInput').fill('rechnung');
  await page.locator('.search-hit', { hasText: 'Mehr Nachrichten anzeigen' }).click();
  await expect(page.locator('#toast')).toContainText('Die Suche ist gerade nicht erreichbar.');
  await expect(page.locator('.search-hit', { hasText: /Rechnung \d/ })).toHaveCount(12);
});

test('search: one failed list of routines does not hide the others', async ({ page, request }) => {
  const other = await (await request.post('/api/bots', { data: { name: 'E2E Sprachweg Zwei' } })).json();
  const made = await (await request.post(`/api/bots/${bot.id}/routines`, { data: { name: 'Quartalsblick', instruction: 'Zahlen', cron: '0 8 1 1 *' } })).json();
  try {
    await page.route(url => url.pathname === `/api/bots/${other.id}/routines`, route => route.fulfill({ status: 500, json: { error: 'kaputt' } }));
    await start(page);
    await page.locator('#openSearch').click();
    await page.locator('#globalSearchInput').fill('quartalsblick');
    await expect(page.locator('.search-hit', { hasText: 'Quartalsblick' })).toBeVisible();
  } finally {
    await request.delete(`/api/routines/${made.id}`);
    await request.delete(`/api/bots/${other.id}`);
  }
});

// ---------------------------------------------------------------- vault
for (const theme of ['light', 'dark']) test(`${theme}: the authenticator key of a login can be removed`, async ({ page, request }) => {
  await look(page, request, theme);
  const made = await (await request.post('/api/secrets', { data: { name: `Forum ${theme}`, kind: 'login', values: { username: 'anna', password: 'pw-123456', totp: 'JBSWY3DPEHPK3PXP' } } })).json();
  try {
    await start(page);
    await settings(page, 'vault');
    await page.locator(`[data-vault-edit="${made.id}"]`).click();
    const totp = page.locator('#vault [data-fld="totp"]');
    await expect(page.locator('#vault [data-fld="password"] [data-vault-remove]')).toHaveCount(0); // needed, never removed
    await totp.getByRole('button').click();
    await expect(totp.locator('input')).toBeDisabled();
    await totp.getByRole('button').click(); // back
    await expect(totp.locator('input')).toBeEnabled();
    await totp.getByRole('button').click();
    await motionDone(page);
    await shot(page, `tresor-${theme}`);
    const sent = page.waitForRequest(call => call.method() === 'PATCH' && call.url().endsWith(`/api/secrets/${made.id}`));
    await page.locator('#vaultSave').click();
    expect((await sent).postDataJSON().values).toEqual({ totp: null });
    await expect(page.locator('#vault')).toHaveCount(0);
  } finally { await request.delete(`/api/secrets/${made.id}`); }
});
