import { mkdirSync, readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';

// ADR 23: the chat shows no mission card. The server's mission routes are mocked from the shared fixture, shifted to "now".
// Screenshots: MISSION_SHOTS=<folder> npm run test:e2e -- missions.spec.js writes them (they never go into the repository).
const fixture = JSON.parse(readFileSync(new URL('../fixtures/missions.json', import.meta.url), 'utf8'));
const SHOTS = process.env.MISSION_SHOTS;

test.afterAll(async ({ request }) => { await request.put('/api/settings', { data: { theme: 'dark' } }); });
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  const bots = await (await request.get('/api/bots')).json();
  if (!bots.length) await request.post('/api/bots', { data: { name: 'Ava' } });
});

/** A fixture view moved to the browser's clock: every timestamp keeps its distance to `serverNow`. */
function shifted(view, botId, over = {}) {
  const delta = Date.now() - view.serverNow;
  const move = value => (typeof value === 'number' ? value + delta : value);
  return {
    ...view,
    chatKey: `bot:${botId}`,
    createdAt: move(view.createdAt), updatedAt: move(view.updatedAt), finishedAt: move(view.finishedAt),
    reportAt: move(view.reportAt), serverNow: Date.now(), ...over,
  };
}

async function open(page, { scheme = 'light', missions = [], messages = (_id, now) => [user(1, 'Hallo', now - 900000), reply(2, 'Hallo, womit kann ich helfen?', now - 890000)] } = {}) {
  await page.emulateMedia({ colorScheme: scheme });
  await page.request.put('/api/settings', { data: { theme: scheme } }); // the server owns the theme; the settings fetch applies it
  const bots = await (await page.request.get('/api/bots')).json();
  const id = bots[0].id, writes = [];
  page.on('request', request => { if (/\/api\/missions/.test(request.url()) && request.method() !== 'GET') writes.push(request.url()); });
  await page.route(url => url.pathname === '/api/missions', route => route.fulfill({ json: missions.map(view => shifted(view, id)) }));
  await page.route(url => url.pathname === `/api/bots/${id}/messages` && !url.search, route => route.request().method() === 'GET'
    ? route.fulfill({ json: messages(id, Date.now()) }) : route.continue());
  await page.goto('/');
  return { id, writes };
}

/** Screenshot that survives a re-render of the feed in the middle of it (the settings fetch repaints the theme once). */
async function shot(locator, name) {
  if (!SHOTS) return;
  const dir = SHOTS;
  mkdirSync(dir, { recursive: true });
  await expect(async () => { await locator.screenshot({ path: `${dir}/${name}.png`, timeout: 3000 }); }).toPass({ timeout: 15000 });
}

const user = (id, text, at) => ({ id, botId: 'x', role: 'user', text, at, status: 'done' });
const reply = (id, text, at) => ({ id, botId: 'x', role: 'bot', text, at, status: 'done' });

test('no mission card, report or stopped line sits in the feed, whatever the missions are', async ({ page }) => {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await open(page, { missions: [fixture.running, fixture.waitingUser, fixture.cancelled], messages: (_id, now) => [user(1, 'Prüf die Quartalszahlen', now - 900000), reply(2, 'Ich fange an.', now - 800000)] });
  await expect(page.locator('#chatColumn .chat-bubble')).toHaveCount(2);
  await expect(page.locator('.chat-mission, .mc-report, .mc-stopped, [data-mission-card]')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('a status answer is a plain bubble without a label', async ({ page }) => {
  await open(page, { messages: (_id, now) => [user(1, 'Stand?', now - 60000), { id: 2, botId: 'x', role: 'status', text: 'Ava arbeitet seit 3 Min. daran. Gerade: Liest deine E-Mails.', at: now - 59000, replyTo: 1, status: 'done' }] });
  const bubble = page.locator('.chat-status-answer');
  await expect(bubble).toContainText('Ava arbeitet seit 3 Min. daran.');
  await expect(bubble).toHaveText('Ava arbeitet seit 3 Min. daran. Gerade: Liest deine E-Mails.');
  await expect(page.locator('.chat-answer-label')).toHaveCount(0);
  await expect(bubble.locator('[aria-live]')).toHaveCount(0);
  await shot(page.locator('#chatColumn'), 'status-answer-light');
});

test('a sent card of three questions lists every answer and the skipped one', async ({ page }) => {
  const question = (id, at, card) => ({ id, botId: 'x', role: 'bot', text: '', at, status: 'done', card: { kind: 'question', ...card } });
  await open(page, { messages: (_id, now) => [
    user(1, 'Hallo', now - 120000),
    question(2, now - 110000, { question: 'Wobei soll ich helfen?', options: ['Kochen', 'Backen'], picked: 0 }),
    question(3, now - 109000, { question: 'Wobei soll ich dich vorher fragen?', options: ['Nachrichten', 'Käufe', 'Löschen'], multi: true, picked: [0, 1] }),
    question(4, now - 108000, { question: 'Wie lang sollen Rezepte sein?', options: ['Kurz', 'Ausführlich'], skipped: true }),
  ] });
  const card = page.locator('.chat-question');
  await expect(card).toHaveClass(/answered/);
  await expect(card.locator('.approval-card__summary-answer')).toHaveText(['Kochen', 'Nachrichten, Käufe', 'Übersprungen']);
  await expect(card.locator('.approval-card__step')).toHaveCount(0);
  await shot(card, 'question-summary-light');
});

test('"Nein" on a yes/no card shows as no, not as skipped', async ({ page }) => {
  const question = (id, at, card) => ({ id, botId: 'x', role: 'bot', text: '', at, status: 'done', card: { kind: 'question', ...card } });
  await open(page, { messages: (_id, now) => [
    user(1, 'Hallo', now - 120000),
    question(2, now - 110000, { question: 'Soll ich das Rezept speichern?', skipped: true }),
    user(3, 'Weiter', now - 100000),
    question(4, now - 90000, { question: 'Wobei soll ich helfen?', options: ['Kochen', 'Backen'], picked: 1 }),
    question(5, now - 89000, { question: 'Soll ich einkaufen?', skipped: true }),
  ] });
  const [single, group] = [page.locator('.chat-question').first(), page.locator('.chat-question').last()];
  await expect(single.locator('.chat-result')).toHaveText('Beantwortet');
  await expect(group.locator('.approval-card__summary-answer')).toHaveText(['Backen', 'Nein']);
  await expect(group.locator('.approval-card__summary-answer[data-skipped]')).toHaveCount(0);
});

test('a status question does not close an open question card', async ({ page }) => {
  await open(page, { messages: (_id, now) => [
    user(1, 'Plane die Reise', now - 120000),
    { id: 2, botId: 'x', role: 'bot', text: '', at: now - 110000, status: 'done', card: { kind: 'question', question: 'Welches Hotel?', options: ['Nord', 'Süd'] } },
    { ...user(3, 'Stand?', now - 60000), statusAsk: true },
    { id: 4, botId: 'x', role: 'status', text: 'Ava arbeitet seit 3 Min. daran.', at: now - 59000, replyTo: 3, status: 'done' },
  ] });
  const card = page.locator('.chat-question');
  await expect(card).toHaveCount(1);
  await expect(card).not.toHaveClass(/answered/);
  await expect(card.getByText('Im Chat beantwortet')).toHaveCount(0);
  await expect(card.getByText('Nord')).toBeVisible();
});

test('a card answer does not close an open question card; a typed message still does', async ({ page }) => {
  const question = (id, text, now, extra = {}) => ({ id, botId: 'x', role: 'bot', text: '', at: now, status: 'done', card: { kind: 'question', question: text, options: ['Nord', 'Süd'], ...extra } });
  const hidden = (id, text, now) => ({ ...user(id, text, now), cardAnswer: true });
  let rows;
  await open(page, { messages: (_id, now) => {
    rows = [
      user(1, 'Plane die Reise', now - 120000),
      question(2, 'Welches Hotel?', now - 110000),
      { id: 3, botId: 'x', role: 'bot', text: '', at: now - 100000, status: 'done', card: { kind: 'handoff', question: 'Bitte anmelden', options: ['Erledigt'], picked: 0 } },
      hidden(4, 'Erledigt', now - 90000),
      { id: 5, botId: 'x', role: 'bot', text: 'Noch eine Frage.', at: now - 80000, status: 'done' },
      question(6, 'Welcher Zug?', now - 70000, { picked: 0, answeredBy: 7 }),
      hidden(7, 'Meine Antworten', now - 60000),
    ];
    return rows;
  } });
  const card = page.locator('.chat-question', { hasText: 'Welches Hotel?' });
  await expect(card).toHaveCount(1);
  await expect(card).not.toHaveClass(/answered/);
  await expect(card.getByText('Nord')).toBeVisible();
});

test('a typed message closes an open question card', async ({ page }) => {
  await open(page, { messages: (_id, now) => [
    user(1, 'Plane die Reise', now - 120000),
    { id: 2, botId: 'x', role: 'bot', text: '', at: now - 110000, status: 'done', card: { kind: 'question', question: 'Welches Hotel?', options: ['Nord', 'Süd'] } },
    user(3, 'Egal, such selbst.', now - 60000),
  ] });
  await expect(page.locator('#chatColumn')).toContainText('Egal, such selbst.');
  await expect(page.locator('.chat-question')).toHaveCount(0);
  // The question stays as a bubble: else the order would stand there without an answer.
  await expect(page.locator('.chat-bubble.bot', { hasText: 'Welches Hotel?' })).toHaveCount(1);
});

test('unanswered first questions leave with the first typed message', async ({ page }) => {
  await open(page, { messages: (_id, now) => [
    { id: 1, botId: 'x', role: 'bot', text: 'Hallo, ich bin neu hier.', at: now - 120000, status: 'done' },
    { id: 2, botId: 'x', role: 'bot', text: '', at: now - 110000, status: 'done', card: { kind: 'question', question: 'Wie heißt du?', options: ['Ava', 'Ben'] } },
    user(3, 'Such mir Schuhe.', now - 60000),
  ] });
  await expect(page.locator('#chatColumn')).toContainText('Such mir Schuhe.');
  await expect(page.locator('#chatColumn')).not.toContainText('Wie heißt du?');
});

test('a reaction shows on every bubble that offers one, also above cards and on a decided card', async ({ page }) => {
  const heart = [{ emoji: '❤️', count: 1, me: true }];
  const row = (id, now, text, card) => ({ id, botId: 'x', role: 'bot', text, at: now - 100000 + id, status: 'done', card, reactions: heart });
  await open(page, { messages: (_id, now) => [
    user(1, 'Plane die Reise', now - 120000),
    row(2, now, 'Nimm Shop A.', { kind: 'block', block: { type: 'grid', columns: ['Shop', 'Preis'], rows: [['A', '5 €'], ['B', '6 €']] } }),
    row(3, now, '', { kind: 'handoff', question: 'Bitte anmelden', options: ['Erledigt'], picked: 0 }),
    row(4, now, '', { kind: 'question', question: 'Welches Hotel?', options: ['Nord', 'Süd'] }),
    user(5, 'Egal, such selbst.', now - 60000),
  ] });
  for (const text of ['Nimm Shop A.', 'Bitte anmelden', 'Welches Hotel?']) {
    await expect(page.locator('.chat-entry', { has: page.locator('.chat-bubble.bot', { hasText: text }) }).locator('[data-reaction]')).toHaveCount(1);
  }
});
