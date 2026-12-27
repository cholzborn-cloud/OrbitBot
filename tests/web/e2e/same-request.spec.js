import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { CARDS } from './helpers/cards.js';
import { botctlCall, runAsOrbi } from './helpers/orbi.js';
import { rmSync, writeFileSync } from './helpers/remote.js';

// Everything an Orbi puts into the chat for one request carries `data-same-request` on the block under it, so the CSS can
// set it close to the block above. Another request, a status line and an old card without a number do not.
test.describe.configure({ mode: 'serial', timeout: 120_000 });

let bot;
const idle = request => expect.poll(async () => (await (await request.get('/api/bots')).json()).find(b => b.id === bot.id).working, { timeout: 60000 }).toBeFalsy();
const messages = async request => (await request.get(`/api/bots/${bot.id}/messages`)).json();
/** The blocks of the chat from the first message of the user on, as [first words, marked]. */
const blocks = page => page.locator('#chatColumn').evaluate(column => {
  const rows = [...column.children].filter(el => el.matches('.chat-run, .chat-system') && el.offsetHeight);
  const name = el => (el.matches('[data-card-run]') ? (el.querySelector('.blk') ? 'Karte' : 'Frage') : el.textContent.trim().slice(0, 12));
  return rows.slice(rows.findIndex(el => el.matches('.from-user'))).map(el => [name(el), el.hasAttribute('data-same-request')]);
});

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  [bot] = await (await request.get('/api/bots')).json();
  await idle(request);
  await request.delete(`/api/bots/${bot.id}/messages`);
});
test.afterAll(async ({ request }) => {
  await idle(request);
  expect((await request.delete(`/api/bots/${bot.id}/messages`)).status()).toBe(200);
});

test('text, card and question of one request are marked; the next request is not', async ({ request, page }) => {
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const out = await runAsOrbi(request, [
    botctlCall('say', { text: 'Ich vergleiche drei Zelte.' }),
    botctlCall('show', { card: CARDS.grid, text: 'Zelt A passt am besten.' }),
    botctlCall('question', { question: 'Welche Farbe?', options: ['Rot', 'Blau'] }),
    'echo END',
  ].join('\n'));
  expect(out).not.toMatch(/HTTP=[45]/);
  const first = [['brain-test', false], ['Ich vergleic', false], ['Zelt A passt', true], ['Karte', true], ['Frage', true]];
  await expect.poll(() => blocks(page)).toEqual(first);
  const all = await messages(request), sent = all.slice(all.findIndex(m => m.role === 'user')).filter(m => m.role === 'bot');
  expect(new Set(sent.map(m => m.requestId)).size).toBe(1);
  expect(sent.at(-1)).toMatchObject({ card: { kind: 'question' }, msgKind: null });

  const next = await runAsOrbi(request, [
    botctlCall('show', { card: { type: 'line', icon: 'check', title: 'Fertig', text: 'Alles da' } }),
    botctlCall('show', { card: CARDS.weather, text: 'Morgen wird es warm.' }),
    'echo END',
  ].join('\n'));
  expect(next).not.toMatch(/HTTP=[45]/);
  await expect.poll(async () => (await blocks(page)).slice(-3).map(([, marked]) => marked)).toEqual([false, false, true]);
  const live = await blocks(page);
  await page.reload();
  await expect.poll(() => blocks(page)).toEqual(live);
});

test('a second result card comes under the question, and nothing above moves', async ({ request, page }) => {
  await idle(request);
  await request.delete(`/api/bots/${bot.id}/messages`);
  await page.setViewportSize({ width: 1200, height: 2400 });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const go = join(process.env.E2E_HOME, 'second-card'); // the second card waits until the test has measured
  rmSync(go, { force: true });
  const running = runAsOrbi(request, [
    botctlCall('show', { card: CARDS.grid, text: 'Der Vergleich.' }),
    botctlCall('question', { question: 'Welche Farbe?', options: ['Rot', 'Blau'] }),
    'n=0; while [ ! -f "$HOME/second-card" ] && [ $n -lt 80 ]; do sleep 0.2; n=$((n+1)); done',
    botctlCall('show', { card: CARDS.weather, text: 'Und das Wetter dazu.' }),
    'echo END',
  ].join('\n'));
  const question = page.locator('#chatColumn [data-card-run]').filter({ hasText: 'Welche Farbe?' });
  await expect(question).toBeVisible();
  const order = () => page.locator('#chatColumn').evaluate(column => {
    const rows = [...column.children].filter(el => el.matches('.chat-run') && el.offsetHeight), base = rows[0].getBoundingClientRect().top;
    return rows.map(el => Math.round(el.getBoundingClientRect().top - base));
  });
  await page.waitForTimeout(1500); // the entry animations are over
  const before = await order();
  writeFileSync(go, '');
  expect(await running).not.toMatch(/HTTP=[45]/);
  await expect(page.locator('#chatColumn')).toContainText('Und das Wetter dazu.');
  await expect.poll(async () => (await order()).length).toBe(before.length + 2);
  await expect.poll(async () => (await order()).slice(0, before.length)).toEqual(before);
  rmSync(go, { force: true });
  await expect(page.locator('#chatColumn > .chat-run').last()).toHaveAttribute('data-same-request', '');
});

test('a place without a photo goes back to the Orbi once, before the card is in the chat', async ({ request }) => {
  await idle(request);
  await request.delete(`/api/bots/${bot.id}/messages`);
  const places = { type: 'places', items: [{ name: 'Testlokal ohne Bild', address: 'Rua 1' }] };
  const call = botctlCall('show', { card: places, text: 'Hier kannst du essen.' });
  const answers = (await runAsOrbi(request, [call, call, 'echo END'].join('\n'))).split('\n').filter(line => line.includes('HTTP='));
  expect(answers[0]).toMatch(/card_without_photo.* HTTP=409/);
  expect(answers[1]).toMatch(/"shown":true.* HTTP=200/);
  expect((await messages(request)).filter(m => m.card?.type === 'places')).toHaveLength(1);
});
