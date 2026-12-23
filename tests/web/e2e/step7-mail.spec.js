import { rmSync, writeFileSync } from './helpers/remote.js';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { motionDone, openPanel } from './helpers.js';
import { shot } from './helpers/shots.js';
import { COMPOSIO as FAKE, endRun, fake, home, idle, messages, nextRun, pollMail, runOutput, useBot, waitForFile } from './helpers/step7.js';

// "Bei neuer Mail" (step 7, ADR 29 D5-D7, D23) against the real orbitbotd and the fake Composio mailbox
// (tests/web/fixtures/fake-composio.mjs). Start both first (see CONTRIBUTING step 7 notes):
//   node tests/web/fixtures/fake-composio.mjs 7422
//   COMPOSIO_API_URL=http://127.0.0.1:7422 MAIL_POLL_SECONDS=3600 + the playwright.config.js env, E2E_PORT=7441
// The server never polls by itself here (3600 s); a test polls with POST /api/routines/:id/mail-poll.
// The Orbi is the fake `claude` running a script (it ends with $HOME/brain-run.answer as its answer, if there is one).
// No real mail is sent anywhere. Shots go to STEP7_SHOTS/{light,dark}/ (helpers/shots.js).
const KEY = 'ak_valid_test_key_123';

test.describe.configure({ mode: 'serial' });

let bot;
let missing = ''; // why the stand-ins are not there: the spec then skips instead of failing a plain `npm run test:e2e`

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true, name: 'Test' } });
  try {
    await fake('/__accounts');
  } catch {
    missing = `the fake Composio is not running on ${FAKE}`;
  }
  if (!missing) {
    const saved = await request.put('/api/setup/composio', { data: { key: KEY } });
    if (!saved.ok()) missing = 'the server does not talk to the fake Composio (start it with COMPOSIO_API_URL)';
  }
  bot = await useBot(request);
});

test.beforeEach(async ({ request }) => {
  test.skip(!!missing, missing);
  await idle(request); // the run of the test before must be over, or a poll finds the Orbi busy and starts nothing
  await fake('/__reset', {});
  await request.delete(`/api/bots/${bot.id}/messages`); // each test starts from an empty chat (a live instance keeps the old ones)
  for (const routine of await (await request.get(`/api/bots/${bot.id}/routines`)).json()) await request.delete(`/api/routines/${routine.id}`);
});

test.afterAll(async ({ request }) => { await request.put('/api/settings', { data: { theme: 'system' } }); });

const mailRoutine = async (request, extra = {}) => {
  const response = await request.post(`/api/bots/${bot.id}/routines`, {
    data: { name: 'Post lesen', instruction: 'Lies die neue Mail und schlag eine Antwort vor.', trigger: { kind: 'mail', toolkit: 'gmail', ...extra } },
  });
  expect(response.status(), await response.text()).toBe(201);
  const routine = await response.json();
  // A new trigger is due at once: the server's own tick would poll it a moment later and take the mail first. Poll
  // it now (the inbox is empty), so the next poll is MAIL_POLL_SECONDS away and only the test polls.
  await poll(request, routine.id);
  return routine;
};
const poll = pollMail;
const later = () => new Date(Date.now() + 5000).toISOString(); // a mail newer than the trigger's start

const orbiPost = (route, body) => `/usr/bin/curl -s -w ' HTTP=%{http_code}\\n' -X POST -H "Authorization: Bearer $ORBITBOT_TOKEN" -H 'Content-Type: application/json' -d '${JSON.stringify(body)}' "$ORBITBOT_URL/api/orbi/${route}"`;

/** Opens the chat and takes a light and a dark shot of `locator`, or of the page. `prepare(page)` runs after
 *  each reload (a reload closes the routines panel), so a shot of the panel must open it there. */
async function shots(page, request, name, locator, prepare) {
  for (const theme of ['light', 'dark']) {
    await request.put('/api/settings', { data: { theme } });
    await page.emulateMedia({ colorScheme: theme });
    await page.reload();
    await expect(page.locator('#connection')).toHaveText(/Live/);
    await page.waitForTimeout(700);
    if (prepare) await prepare(page);
    if (locator) await expect(locator(page).first()).toBeVisible();
    await shot(page, name, { theme });
  }
}

test('mail-routine: no mailbox shows connect card @step7', async ({ page, request }) => {
  await fake('/__accounts', { accounts: [] });
  const refused = await request.post(`/api/bots/${bot.id}/routines`, { data: { name: 'Post', instruction: 'x', trigger: { kind: 'mail', toolkit: 'gmail' } } });
  expect(refused.status()).toBe(400);
  expect((await refused.json()).code).toBe('mail_account_missing');
  expect(await (await request.get(`/api/bots/${bot.id}/routines`)).json()).toEqual([]);
  // The Orbi asks for the mailbox with the ordinary connect card.
  nextRun([orbiPost('plugins/connect', { plugin: 'gmail' }), 'echo END'].join('\n'));
  await request.post(`/api/bots/${bot.id}/messages`, { data: { text: 'Lies meine Mails' } });
  await expect(async () => expect(runOutput()).toContain('END')).toPass({ timeout: 30000 });
  endRun();
  await idle(request);
  expect((await messages(request)).some(m => m.card?.kind === 'connect')).toBeTruthy();
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(page.locator('.chat-card.narrow:has(a[href*="fake.invalid"])').last()).toBeVisible();
  await shots(page, request, 'mail-routine-connect', p => p.locator('.chat-card.narrow:has(a[href*="fake.invalid"])'));
});

test('mail-routine: set up shows status line @step7', async ({ page, request }) => {
  await mailRoutine(request);
  await page.goto('/');
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await openPanel(page);
  const row = page.locator('#rtView .rt-row').first();
  await expect(row).toContainText('Bei neuer Mail · test-gmail@example.com');
  await row.locator('.rt-row-text').click();
  await expect(row.getByRole('button', { name: 'Ändern' })).toBeVisible(); // the form changes task and name; the trigger stays as it is
  await expect(row.getByRole('button', { name: 'Löschen' })).toBeVisible();
  await expect(row.getByRole('switch')).toBeChecked();
  await shots(page, request, 'mail-routine-row', p => p.locator('#rtView .rt-row'), async p => {
    await openPanel(p);
    const open = p.locator('#rtView .rt-row').first();
    await expect(open).toContainText('Bei neuer Mail · test-gmail@example.com');
    await open.locator('.rt-row-text').click();
    await expect(open.getByRole('button', { name: 'Löschen' })).toBeVisible();
    await expect(open.getByRole('button', { name: 'Jetzt prüfen' })).toBeVisible();
    await motionDone(p);
  });
  // Pausing keeps the trigger but stops the polling.
  const [routine] = await (await request.get(`/api/bots/${bot.id}/routines`)).json();
  const paused = await (await request.patch(`/api/routines/${routine.id}`, { data: { enabled: false } })).json();
  expect(paused.trigger.status).toBe('paused');
});

test('mail-neu: new mail → line + draft with quote and attachment → Senden → fake got reply in thread @step7', async ({ page, request }) => {
  const routine = await mailRoutine(request);
  // A file in the Orbi's chat that the answer takes along.
  const uploaded = await request.post(`/api/bots/${bot.id}/attachments?name=${encodeURIComponent('zahlung.txt')}`, {
    data: Buffer.from('Überweisung am Dienstag'), headers: { 'Content-Type': 'text/plain' },
  });
  expect(uploaded.ok(), await uploaded.text()).toBeTruthy();
  const file = await uploaded.json();
  await fake('/__inbox', { id: 'm_anna', from: 'Anna <anna@example.com>', subject: 'Rechnung 12', body: 'Bitte um Zahlung bis Montag.', threadId: 'thread_77', date: later() });
  // The Orbi answers with a draft; the event id arrives through a file once the server has recorded the mail.
  rmSync(join(home(), 'mail-event-id'), { force: true }); // one of an earlier run would let the script go on at once
  nextRun([
    waitForFile('mail-event-id'),
    orbiPost('draft', { channel: 'email', recipients: [], body: 'Danke, ich zahle morgen.', replyTo: '__ID__', attachments: [file.id] }).replace('"__ID__"', `'"$(cat "$HOME/mail-event-id")"'`),
    'echo END',
  ].join('\n'));
  const polled = await poll(request, routine.id);
  expect(polled).toMatchObject({ seen: 1, started: 1 });
  const [event] = (await (await request.get(`/api/routines/${routine.id}/mail-events`)).json()).events;
  writeFileSync(join(home(), 'mail-event-id'), String(event.id));
  await expect(async () => expect(runOutput()).toContain('END')).toPass({ timeout: 30000 });
  endRun();
  rmSync(join(home(), 'mail-event-id'), { force: true });
  expect(runOutput()).toMatch(/HTTP=201/);
  await idle(request);
  const list = await messages(request);
  const line = list.find(m => m.card?.kind === 'line' && m.card.title === 'Neue Mail');
  expect(line.card.text).toBe('anna@example.com · Rechnung 12');
  const draft = list.find(m => m.card?.kind === 'draft');
  expect(draft.card).toMatchObject({ recipients: ['anna@example.com'], subject: 'Re: Rechnung 12' });
  expect(draft.card.inReplyTo.quote).toBe('Bitte um Zahlung bis Montag.');
  expect(draft.card.attachments.map(item => item.name)).toEqual(['zahlung.txt']);
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const card = page.locator('.chat-card.draft').last();
  await expect(card.locator('.chat-reply-quote')).toContainText('Bitte um Zahlung bis Montag.');
  // An answer has only its text to edit: no thread id row, no subject or address inputs.
  await expect(card).not.toContainText('thread_id');
  await expect(card.locator('input.chat-field')).toHaveCount(0);
  await expect(card.locator('textarea[data-df="body"]')).toBeVisible();
  await expect(card).toContainText('zahlung.txt');
  await shots(page, request, 'mail-neu-draft', p => p.locator('.chat-card.draft'));
  expect((await fake('/__sent')).replied).toEqual([]); // nothing is sent before Senden
  await page.locator('.chat-card.draft [data-draft="send"]').last().click();
  await expect(async () => {
    const { replied } = await fake('/__sent');
    expect(replied).toHaveLength(1);
    expect(replied[0]).toMatchObject({ slug: 'GMAIL_REPLY_TO_THREAD', threadId: 'thread_77', body: 'Danke, ich zahle morgen.', to: 'anna@example.com' });
  }).toPass({ timeout: 15000 });
  // The file went to the fake's upload address and the reply names it by its key.
  const { replied, uploads } = await fake('/__sent');
  expect(uploads).toHaveLength(1);
  expect(uploads[0]).toMatchObject({ name: 'zahlung.txt', tool: 'GMAIL_REPLY_TO_THREAD', text: 'Überweisung am Dienstag' });
  expect(replied[0].attachment).toMatchObject({ name: 'zahlung.txt', s3key: uploads[0].key });
});

test('error: account lost → connect card @step7', async ({ page, request }) => {
  const routine = await mailRoutine(request);
  const connectCards = async () => (await messages(request)).filter(m => m.card?.kind === 'connect').length;
  const before = await connectCards();
  await fake('/__accounts', { accounts: [{ id: 'ca_fake_gmail', toolkit: 'gmail', status: 'EXPIRED' }] });
  expect((await poll(request, routine.id)).status).toBe('error_auth');
  expect((await poll(request, routine.id)).status).toBe('error_auth');
  expect(await connectCards()).toBe(before + 1); // once, not once per poll
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(page.locator('.chat-card.narrow:has(a[href*="fake.invalid"])').last()).toBeVisible();
  await shots(page, request, 'mail-routine-lost', p => p.locator('.chat-card.narrow:has(a[href*="fake.invalid"])'));
  // The user connects again: the trigger takes the new account and goes on.
  await fake('/__accounts', { accounts: [{ id: 'ca_fake_gmail_2', toolkit: 'gmail', status: 'ACTIVE' }] });
  expect((await poll(request, routine.id)).status).toBe('active');
  const state = await (await request.get(`/api/routines/${routine.id}/mail-events`)).json();
  expect(state.trigger.accountId).toBe('ca_fake_gmail_2');
});

test('error: mail quota used up → one line, then the box works again @step7', async ({ page, request }) => {
  const routine = await mailRoutine(request);
  const lines = async () => (await messages(request)).filter(m => m.card?.title === 'Postfach pausiert').length;
  const before = await lines();
  await fake('/__mode', { mode: 'quota' });
  expect((await poll(request, routine.id)).status).toBe('error_quota');
  expect((await poll(request, routine.id)).status).toBe('error_quota');
  expect(await lines()).toBe(before + 1); // said once, not once per poll
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const line = page.getByText('Das Mail-Limit ist voll').last();
  await expect(line).toBeVisible();
  await shots(page, request, 'mail-routine-quota', p => p.getByText('Das Mail-Limit ist voll'));
  await fake('/__mode', { mode: 'ok' });
  expect((await poll(request, routine.id)).status).toBe('active');
});

test('error: mailbox key rejected → connect card once @step7', async ({ page, request }) => {
  const routine = await mailRoutine(request);
  const connectCards = async () => (await messages(request)).filter(m => m.card?.kind === 'connect').length;
  const before = await connectCards();
  await fake('/__mode', { mode: 'auth_error' });
  expect((await poll(request, routine.id)).status).toBe('error_auth');
  expect((await poll(request, routine.id)).status).toBe('error_auth');
  expect(await connectCards()).toBe(before + 1);
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(page.locator('.chat-card.narrow:has(a[href*="fake.invalid"])').last()).toBeVisible();
  await shots(page, request, 'mail-routine-auth', p => p.locator('.chat-card.narrow:has(a[href*="fake.invalid"])'));
  // "Jetzt prüfen" again posts nothing new in the chat: the card itself says the mailbox must be connected again.
  await openPanel(page);
  const row = page.locator('#rtView .rt-row').first();
  await row.locator('.rt-row-text').click();
  await row.getByRole('button', { name: 'Jetzt prüfen' }).click();
  await expect(row.locator('.rt-polled')).toContainText('Das Postfach ist nicht mehr verbunden. Verbinde es in den Einstellungen neu.');
  expect(await connectCards()).toBe(before + 1);
  await fake('/__mode', { mode: 'ok' });
});

// Nutzertest step 8 (W4): the obvious test mail to oneself is skipped as a loop (ADR 29 D7), but not in silence.
test('own mail: "Jetzt prüfen" says why it did not run, the chat says it once @step7', async ({ page, request }) => {
  await mailRoutine(request);
  await fake('/__inbox', { id: 'm_self', from: 'Ich <Test-Gmail@example.com>', subject: 'Probe', body: 'Hallo', date: later() });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await openPanel(page);
  const row = page.locator('#rtView .rt-row').first();
  await row.locator('.rt-row-text').click();
  await row.getByRole('button', { name: 'Jetzt prüfen' }).click();
  // The result carries the time of the check, so an old one never looks new; screen readers hear it from one lasting region.
  await expect(row.locator('.rt-polled')).toHaveText(/^Heute \d{1,2}:\d{2} · Geprüft: 1 neue Mail, übersprungen: von deiner eigenen Adresse$/);
  await expect(page.locator('body > .rt-announce')).toHaveText('Geprüft: 1 neue Mail, übersprungen: von deiner eigenen Adresse');
  await expect(page.locator('#chatFeed')).toContainText('Post lesen: Mails von dir selbst zählen nicht, teste von einer anderen Adresse.');
  await motionDone(page);
  await page.screenshot({ path: test.info().outputPath('mail-own-skipped.png') });
  // The same mail again is not new; the chat line comes once.
  await row.getByRole('button', { name: 'Jetzt prüfen' }).click();
  await expect(row.locator('.rt-polled')).toHaveText(/^Heute \d{1,2}:\d{2} · Geprüft: keine neue Mail$/);
  // In "Alle Routinen" (an aria-modal dialog) screen readers hear the result from a region inside that dialog.
  await page.keyboard.press('ControlOrMeta+k');
  await page.locator('#globalSearchInput').fill('Alle Routinen');
  await page.locator('.search-hit', { hasText: 'Alle Routinen' }).click();
  const view = page.getByRole('dialog', { name: 'Alle Routinen' });
  const all = view.locator('.rt-row').first();
  await all.locator('.rt-row-text').click();
  await all.getByRole('button', { name: 'Jetzt prüfen' }).click();
  await expect(page.locator('.rt-overview > .rt-announce')).toHaveText('Geprüft: keine neue Mail');
  await expect(page.locator('.rt-overview > .rt-announce')).toHaveAttribute('role', 'status');
  await page.keyboard.press('Escape');
  await expect(view).toHaveCount(0);
  // Paused, the card no longer shows the result of a check from before.
  await row.locator('[data-toggle]').click();
  await expect(row.locator('.rt-pause')).toHaveText('Pausiert');
  await expect(row.locator('.rt-polled')).toBeEmpty();
  expect((await messages(request)).filter(m => m.card?.title === 'Eigene Mail übersprungen')).toHaveLength(1);
});

test('error: duplicate mail → one run @step7', async ({ request }) => {
  const routine = await mailRoutine(request);
  await fake('/__inbox', { id: 'm_dup', from: 'boss@example.com', subject: 'Zweimal', body: 'Hallo', date: later() });
  nextRun('echo END');
  expect(await poll(request, routine.id)).toMatchObject({ seen: 1, started: 1 });
  expect(await poll(request, routine.id)).toMatchObject({ seen: 0, started: 0, skipped: {} }); // read again, but not new
  await expect(async () => expect(runOutput()).toContain('END')).toPass({ timeout: 30000 });
  endRun();
  await idle(request);
  const runs = await (await request.get(`/api/routines/${routine.id}/runs`)).json();
  expect(runs).toHaveLength(1);
  expect((await messages(request)).filter(m => m.card?.title === 'Neue Mail' && m.card.text.includes('Zweimal'))).toHaveLength(1);
});

test('only-if mismatch → no bubble @step7', async ({ request }) => {
  const routine = await mailRoutine(request, { onlyIf: 'es geht um Geld' });
  await fake('/__inbox', { id: 'm_news', from: 'news@example.com', subject: 'Newsletter', body: 'Neue Angebote', date: later() });
  nextRun('echo END', 'STILL'); // the Orbi decides the condition does not hold
  expect(await poll(request, routine.id)).toMatchObject({ started: 1 });
  await expect(async () => expect(runOutput()).toContain('END')).toPass({ timeout: 30000 });
  await idle(request); // the Orbi reads its answer after END: endRun would take it away
  endRun();
  await expect(async () => {
    const [run] = await (await request.get(`/api/routines/${routine.id}/runs`)).json();
    expect(run.status).toBe('skipped');
  }).toPass({ timeout: 15000 });
  const visible = (await messages(request)).filter(m => !m.cardAnswer && (m.role === 'bot' || m.role === 'routine'));
  expect(visible.filter(m => m.text?.includes('STILL') || m.card?.text?.includes('Newsletter'))).toEqual([]);
  const [seen] = (await (await request.get(`/api/routines/${routine.id}/mail-events`)).json()).events;
  expect(seen.outcome).toBe('still');
});

test('only-if mismatch through botctl say STILL → no bubble, run skipped @step7', async ({ request }) => {
  const routine = await mailRoutine(request, { onlyIf: 'es geht um Geld' });
  await fake('/__inbox', { id: 'm_news2', from: 'news@example.com', subject: 'Angebote', body: 'Neue Angebote', date: later() });
  // A real Orbi answers with `botctl say`; its closing text is something else.
  nextRun([orbiPost('say', { text: 'STILL' }), 'echo END'].join('\n'), 'Erledigt');
  expect(await poll(request, routine.id)).toMatchObject({ started: 1 });
  await expect(async () => expect(runOutput()).toContain('END')).toPass({ timeout: 30000 });
  endRun();
  await idle(request);
  await expect(async () => {
    const [run] = await (await request.get(`/api/routines/${routine.id}/runs`)).json();
    expect(run.status).toBe('skipped');
  }).toPass({ timeout: 15000 });
  const visible = (await messages(request)).filter(m => !m.cardAnswer && (m.role === 'bot' || m.role === 'routine'));
  expect(visible.filter(m => m.text?.includes('STILL') || m.card?.text?.includes('Angebote'))).toEqual([]);
  const [seen] = (await (await request.get(`/api/routines/${routine.id}/mail-events`)).json()).events;
  expect(seen.outcome).toBe('still');
});
