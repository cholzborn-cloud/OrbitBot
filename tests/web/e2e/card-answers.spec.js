import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { motionDone } from './helpers.js';

// What a card does after its button: a sign-in and another model lead back to the order that failed, and a secure form takes
// only a complete answer. The chat's messages and the sign-in are mocked. With SHOTS_DIR set the spec saves screenshots.

const NAME = 'E2E Kartenantwort';
let bot;

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, theme: 'light', language: 'de' } });
  for (const old of await (await request.get('/api/bots')).json()) if (old.name === NAME) await request.delete(`/api/bots/${old.id}`);
  bot = await (await request.post('/api/bots', { data: { name: NAME, harness: 'codex' } })).json();
});
test.afterAll(async ({ request }) => {
  await request.put('/api/settings', { data: { theme: 'light' } });
  if (bot) await request.delete(`/api/bots/${bot.id}`);
});

const shot = (page, name) => process.env.SHOTS_DIR ? page.locator('.main').screenshot({ path: join(process.env.SHOTS_DIR, `${name}.png`) }) : null;

/** The chat with `rows` ({role, text, card, error}), ids from 1. */
async function chat(page, rows) {
  const messages = rows.map((row, index) => ({ id: index + 1, botId: bot.id, text: '', at: Date.now() - 60000 + index, status: 'done', ...row }));
  await page.route(url => url.pathname === `/api/bots/${bot.id}/messages`, route => route.request().method() === 'GET' ? route.fulfill({ json: messages }) : route.fallback());
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await page.evaluate(() => localStorage.clear()); // closed cards of an earlier test
  await page.reload();
  await expect(page.locator('#chatName')).toHaveText(NAME);
}
/** A sign-in that works at once; `state` is what the check of the programs says afterwards. */
async function signIn(page, harness, state) {
  await page.route(`**/api/harnesses/${harness}/login`, route => route.fulfill({ json: { id: 'fake1' } }));
  await page.route('**/api/logins/fake1', route => route.fulfill({ json: { id: 'fake1', status: 'done' } }));
  await page.route(url => url.pathname === '/api/harnesses/auth', route => route.fulfill({ json: { harnesses: [{ id: harness, canLogin: true, ...state() }] } }));
}
/** Counts the retries; `status` 409: the server refuses. */
async function retries(page, status = 200) {
  const sent = [];
  await page.route(`**/api/bots/${bot.id}/retry`, route => { sent.push(route.request().postDataJSON()); return route.fulfill(status === 200 ? { json: { ok: true } } : { status, json: { error: 'no', code: 'retry_not_possible' } }); });
  return sent;
}
const OUT = 'Ich bin gerade abgemeldet. Melde mich kurz unter Einstellungen → Programme neu an.';
const failed = (harness, more = {}) => [{ role: 'user', text: 'Mach das bitte.' }, { role: 'bot', text: OUT, error: true, card: { kind: 'error', fix: 'login', turn: 1, harness, ...more } }];

test('the sign-in card names the program that failed, and after the sign-in its order runs again, once', async ({ page }) => {
  await signIn(page, 'claude', () => ({ state: 'ok' }));
  const sent = await retries(page);
  await chat(page, failed('claude')); // the Orbi itself uses Codex
  const card = page.locator('.chat-card.hint');
  await expect(card).toContainText('Claude Code ist nicht angemeldet');
  await card.locator('[data-sign-in="claude"]').click();
  await expect.poll(() => sent).toEqual([{ messageId: 2 }]);
  await expect(card).toHaveCount(0);
  await expect(page.locator('#toast')).toHaveCount(0);
});

for (const [who, first, says] of [['an order of the user', { role: 'user', text: 'Mach das bitte.' }, true], ['a first greeting, which starts by itself,', { role: 'wake', text: '[first run]' }, false]]) {
  test(`${who} the server does not run again ${says ? 'has to be sent again' : 'needs no hint'}`, async ({ page }) => {
    await signIn(page, 'claude', () => ({ state: 'ok' }));
    const sent = await retries(page, 409);
    await chat(page, [first, failed('claude')[1]]);
    await page.locator('[data-sign-in="claude"]').click();
    await expect.poll(() => sent.length).toBe(1);
    await expect(page.locator('.chat-card.hint')).toHaveCount(0);
    if (says) await expect(page.locator('#toast')).toContainText('Schick den Auftrag bitte noch einmal');
    else await expect(page.locator('#toast')).toHaveCount(0);
  });
}

for (const theme of ['light', 'dark']) test(`${theme}: an account Google holds back keeps the card with the link, until the check says it is free`, async ({ page, request }) => {
  await request.put('/api/settings', { data: { theme } });
  await page.emulateMedia({ colorScheme: theme });
  let free = false;
  await signIn(page, 'antigravity', () => free ? { state: 'ok' } : { state: 'login', reason: 'verify', verifyUrl: 'https://accounts.google.com/verify' });
  const sent = await retries(page);
  await chat(page, failed('antigravity'));
  await page.locator('[data-sign-in="antigravity"]').click();
  const card = page.locator('.chat-card.hint');
  await expect(card).toContainText('wenn du es bei Google bestätigst');
  await expect(card.getByRole('link', { name: 'Bestätigen' })).toHaveAttribute('href', 'https://accounts.google.com/verify');
  await motionDone(page);
  await shot(page, `konto-bestaetigen-${theme}`);
  expect(sent).toEqual([]);
  free = true;
  await card.locator('[data-sign-in-check]').click();
  await expect.poll(() => sent).toEqual([{ messageId: 2 }]);
  await expect(card).toHaveCount(0);
});

for (const theme of ['light', 'dark']) test(`${theme}: a model that is gone offers "Nochmal versuchen" beside the choice, not for a job of another Orbi or twice`, async ({ page, request }) => {
  await request.put('/api/settings', { data: { theme } });
  await page.emulateMedia({ colorScheme: theme });
  const sent = await retries(page);
  const gone = more => [{ role: 'user', text: 'Mach das bitte.' }, { role: 'bot', text: 'Dieses Modell gibt es nicht mehr.', error: true, card: { kind: 'error', fix: 'model', turn: 1, harness: 'codex', ...more } }];
  await chat(page, gone({ delegated: true }));
  await expect(page.locator('[data-error-fix="model"]')).toBeVisible();
  await expect(page.locator('[data-error-fix="retry"]')).toHaveCount(0);
  await page.unrouteAll({ behavior: 'ignoreErrors' });
  const again = await retries(page);
  await chat(page, gone());
  await expect(page.locator('[data-error-fix]')).toHaveText(['Modell wählen', 'Nochmal versuchen']);
  await motionDone(page);
  await shot(page, `modell-weg-${theme}`);
  await page.locator('[data-error-fix="retry"]').click();
  await expect.poll(() => again).toEqual([{ messageId: 2 }]);
  expect(sent).toEqual([]);
});

for (const theme of ['light', 'dark']) test(`${theme}: a secure form takes a login only with its password`, async ({ page, request }) => {
  await request.put('/api/settings', { data: { theme } });
  await page.emulateMedia({ colorScheme: theme });
  const sent = [];
  await page.route('**/api/secure-forms/1', route => { sent.push(route.request().postDataJSON()); return route.fulfill({ status: 409, json: { error: 'This secure form was already filled', code: 'form_already_filled' } }); });
  await chat(page, [{ role: 'card', card: { kind: 'secureForm', secretName: 'forum', secretKind: 'login', fields: ['username', 'password'], status: 'pending', site: 'https://forum.example' } }]);
  await page.locator('.chat-card').getByRole('button', { name: /Öffnen|Ausfüllen|Eintragen/ }).first().click();
  const form = page.locator('.chat-secure-dialog');
  await form.locator('[data-secret="username"]').fill('anna');
  await form.locator('[data-secret="username"]').press('Enter');
  await expect(form.locator('.dialog-error')).toHaveText('Fülle „Passwort“ aus.');
  await expect(form.locator('[data-secret="password"]')).toBeFocused();
  await motionDone(page);
  if (process.env.SHOTS_DIR) await page.screenshot({ path: join(process.env.SHOTS_DIR, `sicheres-formular-${theme}.png`) });
  expect(sent).toEqual([]);
  await form.locator('[data-secret="password"]').fill('pw-123456');
  await form.locator('[data-secure-save]').click();
  await expect.poll(() => sent).toEqual([{ values: { username: 'anna', password: 'pw-123456' } }]);
  await expect(form.locator('.dialog-error')).toHaveText('Das ist schon gespeichert. Du kannst das Fenster schließen.');
});
