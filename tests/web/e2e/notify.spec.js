import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { orbiCall, runAsOrbi } from './helpers/orbi.js';

// What the Mac app is asked to announce: one right notification for each news, none for old news. The Mac app is a stand-in
// that keeps its calls; the server is the real one.

const NAME = 'E2E Melder';
const ALL = { enabled: true, direct: true, group: true, routine: true, approval: true };
let bot;

test.beforeAll(async ({ request }) => {
  for (const old of await (await request.get('/api/bots')).json()) if (old.name === NAME) await request.delete(`/api/bots/${old.id}`);
  bot = await (await request.post('/api/bots', { data: { name: NAME } })).json();
});
test.beforeEach(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, language: 'de', sound: false, notifications: ALL } });
});
test.afterAll(async ({ request }) => {
  if (bot) await request.delete(`/api/bots/${bot.id}`);
});

/** Opens the chat in a Mac window that is not in front; returns `send`, an event as the server's stream would bring it. */
async function start(page) {
  await page.addInitScript(() => {
    window.calls = []; window.focused = false;
    document.hasFocus = () => window.focused;
    window.__TAURI__ = { core: { invoke: async (command, args) => {
      if (command === 'notify') window.calls.push(args);
      return command === 'permission_status' ? { notifications: true } : null;
    } }, event: { listen: async () => () => {} } };
    const Source = window.EventSource;
    window.EventSource = class extends Source { constructor(...args) { super(...args); window.source = this; } };
  });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.waitForTimeout(300);
  return event => page.evaluate(event => { window.source.dispatchEvent(new MessageEvent('message', { data: JSON.stringify(event) })); }, event);
}
const notified = page => page.evaluate(() => window.calls);
const bodies = async page => (await notified(page)).map(call => call.body);
const said = (id, text, more = {}) => ({ type: 'message', message: { id, botId: bot.id, role: 'bot', text, at: Date.now(), status: 'done', ...more } });
const grouped = (id, text, more = {}) => ({ type: 'groupMessage', message: { id, groupId: 'g1', sender: bot.id, text, at: Date.now(), ...more } });

test('an old message that changes again is no news', async ({ page }) => {
  const send = await start(page);
  const at = Date.now() - 24 * 3600_000;
  await send(said(920001, 'Von gestern', { at, steps: { count: 3 } }));
  await send(said(920002, 'Frage von gestern', { at, card: { kind: 'question', question: 'Von gestern?', picked: 0, rev: 1 } }));
  await send(grouped(920003, 'Gruppe von gestern', { at }));
  await send(said(920004, 'Neu'));
  await page.waitForTimeout(200);
  expect(await bodies(page)).toEqual(['Neu']);
});

test('a card that was answered elsewhere is not announced as a reply', async ({ page, request }) => {
  await request.put('/api/settings', { data: { notifications: { ...ALL, approval: false } } });
  const send = await start(page);
  const card = { kind: 'approval', status: 'pending', reason: 'loeschen' };
  await send(said(921001, 'Ordner löschen', { card }));
  await send(said(921001, 'Ordner löschen', { card: { ...card, status: 'allowed', rev: 1 } }));
  await page.waitForTimeout(200);
  expect(await bodies(page)).toEqual([]);
});

test('the notification is one plain line, and a reply of only files names them', async ({ page }) => {
  const send = await start(page);
  await send(said(922001, '**Fertig:** die [Liste](https://example.com) liegt `hier`.\n\n- eins'));
  await send(said(922002, ''));
  await send(said(922002, '', { attachments: [{ name: 'Liste.pdf' }] }));
  await send(said(922003, '', { card: { kind: 'question', question: 'Soll es **drinnen** sein?' } }));
  await send(grouped(922004, 'Aus der **Gruppe**'));
  await expect.poll(() => bodies(page)).toEqual(['Fertig: die Liste liegt hier. eins', 'Liste.pdf', 'Soll es drinnen sein?', 'Aus der Gruppe']);
});

test('how a group shares out its work is not announced', async ({ page }) => {
  const send = await start(page);
  await send(grouped(923001, 'Lead fragt Zwei', { msgKind: 'route' }));
  await send(grouped(923002, 'Ich hätte auch etwas', { msgKind: 'member' }));
  await send(grouped(923003, 'Stand?', { kind: 'status_answer' }));
  await send(grouped(923004, 'Das Ergebnis'));
  await expect.poll(() => bodies(page)).toEqual(['Das Ergebnis']);
});

test('a switch turned off while the stream was down counts after the reload', async ({ page }) => {
  const send = await start(page);
  await page.route('**/api/settings', async route => {
    const response = await route.fetch();
    const settings = await response.json();
    return route.fulfill({ response, json: { ...settings, notifications: { ...ALL, direct: false } } });
  });
  const reloaded = page.waitForResponse('**/api/settings');
  await send({ type: 'resync' });
  await reloaded;
  await page.waitForTimeout(500);
  await send(said(924001, 'Darf nicht klingeln'));
  await page.waitForTimeout(200);
  expect(await bodies(page)).toEqual([]);
});

test('a finished Auftrag and the answer about it are one notification', async ({ page, request }) => {
  await start(page);
  const [first] = await (await request.get('/api/bots')).json();
  writeFileSync(join(process.env.E2E_HOME, 'brain-run.answer'), 'Die Blumen sind gegossen.');
  const out = await runAsOrbi(request, [
    orbiCall('mission/plan', { title: 'Blumen', goal: 'Blumen giessen', doneWhen: 'Blumen sind nass', steps: ['Kanne holen'] }),
    orbiCall('mission/steps/1', { action: 'done', proof: { kind: 'text', value: 'ok' } }),
    orbiCall('mission/finish', {}),
    'echo END',
  ].join('\n'));
  expect(out).not.toMatch(/HTTP=[45]/);
  await page.waitForTimeout(1000);
  expect((await notified(page)).filter(call => call.title === first.name)).toEqual([{ title: first.name, body: 'Die Blumen sind gegossen.', chat: `bot:${first.id}` }]);
});

test('an answer read in front is not followed by "Task finished" later', async ({ page }) => {
  const send = await start(page);
  const view = { id: 930000, chatKey: `bot:${bot.id}`, chatName: NAME, card: { title: 'Blumen' }, status: 'done', lastEventId: 930001 };
  await send({ type: 'status', botId: bot.id, working: true });
  await send({ type: 'mission', mission: view, changed: { from: 'running', to: 'done' }, eventId: 930001 });
  await page.evaluate(() => { window.focused = true; });
  await send(said(930002, 'Die Blumen sind gegossen.'));
  await page.evaluate(() => { window.focused = false; });
  await send({ type: 'status', botId: bot.id, working: false });
  await page.waitForTimeout(300);
  expect(await bodies(page)).toEqual([]);
  // Without any answer the finished task is still announced, also after that turn.
  await send({ type: 'mission', mission: { ...view, id: 930003 }, changed: { from: 'running', to: 'done' }, eventId: 930004 });
  await expect.poll(() => bodies(page)).toEqual(['Auftrag fertig: Blumen']);
});

test('a reply that came while the stream was down is announced once it is back', async ({ page, request }) => {
  await start(page);
  // Something happens first, so the page has seen an event id.
  await request.patch(`/api/bots/${bot.id}`, { data: { job: 'Melden' } });
  await page.waitForTimeout(500);
  await page.route('**/api/events*', route => route.abort());
  await page.evaluate(() => { // what a sleeping Mac or a restarted tunnel does: the browser gives the stream up
    Object.defineProperty(window.source, 'readyState', { get: () => 2 });
    window.source.close();
    window.source.onerror();
  });
  const [first] = await (await request.get('/api/bots')).json();
  await runAsOrbi(request, `${orbiCall('say', { text: 'Während du weg warst', final: true })}\necho END`);
  await page.unroute('**/api/events*');
  await expect.poll(() => bodies(page), { timeout: 40000 }).toContain('Während du weg warst');
  expect((await notified(page)).filter(call => call.body === 'Während du weg warst')).toEqual([{ title: first.name, body: 'Während du weg warst', chat: `bot:${first.id}` }]);
});

test('a notification names its chat, and a click on it opens that chat in front of the settings', async ({ page, request }) => {
  const other = await (await request.post('/api/bots', { data: { name: 'E2E Nachbar' } })).json();
  try {
    const send = await start(page);
    await send({ type: 'message', message: { id: 920901, botId: other.id, role: 'bot', text: 'Fertig', at: Date.now(), status: 'done' } });
    await send(grouped(920902, 'Aus der Gruppe'));
    // The new Orbi greets by itself, sometimes only now: its greeting is announced, too.
    await expect.poll(async () => (await notified(page)).filter(call => ['Fertig', 'Aus der Gruppe'].includes(call.body)).map(call => call.chat)).toEqual([`bot:${other.id}`, 'group:g1']);
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('orbit:open-settings', { detail: { page: 'general' }, cancelable: true })));
    await expect(page.locator('#settingsWindow')).toBeVisible();
    await page.evaluate(chat => window.dispatchEvent(new CustomEvent('orbit:open-chat', { detail: { chat } })), `bot:${other.id}`);
    await expect(page).toHaveURL(new RegExp(`#bot=${other.id}$`));
    await expect(page.locator('#settingsWindow')).toBeHidden();
  } finally { await request.delete(`/api/bots/${other.id}`); }
});
