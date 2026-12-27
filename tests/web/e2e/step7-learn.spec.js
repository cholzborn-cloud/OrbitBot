import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from './helpers/remote.js';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { orbiCall, runAsOrbi } from './helpers/orbi.js';
import { shot } from './helpers/shots.js';
import { memoryTest } from './helpers/memory-test.js';

// The learning track of step 7 (ADR 29): teach a task on the live screen (vormachen), logins from 1Password (onepassword)
// and importing what another assistant knows (gedaechtnis). The server runs with two stand-ins (playwright.config.js):
// teaching without a container is on while $E2E_DATA/teach-fixture exists, and 1Password answers from
// $E2E_DATA/op-fixture.json (a missing file is a missing `op`). The Orbi is the fake `claude` running a script.
// Proof screenshots: tests/web/gallery/shots/step7/{light,dark}/<flow>-<state>.png.

test.describe.configure({ mode: 'serial' });

const data = () => process.env.E2E_DATA;
const teachFixture = () => join(data(), 'teach-fixture');
const opFixture = () => join(data(), 'op-fixture.json');
const userMd = () => readFileSync(join(data(), 'data', 'USER.md'), 'utf8');

let bot;
test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  [bot] = await (await request.get('/api/bots')).json();
  // A run that stopped half way (a failed test) can leave the lesson open and the Orbi paused: close it first.
  if (bot.takeover) await request.post(`/api/bots/${bot.id}/teach`, { data: { on: false } });
  await request.post(`/api/bots/${bot.id}/pause`, { data: { paused: false } });
});
// Each flow starts from an empty chat, so its screenshot shows only its own cards.
test.beforeEach(async ({ request }) => { await request.delete(`/api/bots/${bot.id}/messages`); });
test.afterAll(async ({ request }) => {
  rmSync(teachFixture(), { force: true });
  rmSync(opFixture(), { force: true });
  await request.put('/api/settings', { data: { theme: 'system' } });
});

const messages = async request => (await (await request.get(`/api/bots/${bot.id}/messages`)).json());
const cards = async (request, kind) => (await messages(request)).filter(m => m.card?.kind === kind);

async function openChat(page, theme) {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
}

async function bothThemes(request, page, name, ready) {
  for (const theme of ['light', 'dark']) {
    await request.put('/api/settings', { data: { theme } });
    await openChat(page, theme);
    await ready();
    await shot(page, name, { theme });
  }
}

// ---------------------------------------------------------------- vormachen

test('vormachen: a local computer without the fixture answers teach_needs_screen @step7', async ({ request }) => {
  rmSync(teachFixture(), { force: true });
  const answer = await request.post(`/api/bots/${bot.id}/teach`, { data: { on: true, task: 'Rechnung holen' } });
  expect(answer.status()).toBe(409);
  const body = await answer.json();
  expect(body.code).toBe('teach_needs_screen');
  expect(body.error).toContain('Live-Bildschirm');
  // The Orbi's own route says the same, and nothing was paused.
  const out = await runAsOrbi(request, [orbiCall('teach', { task: 'Rechnung holen' }), 'echo END'].join('\n'));
  expect(out).toMatch(/"code":"teach_needs_screen".* HTTP=409/);
  const [now] = await (await request.get('/api/bots')).json();
  expect(now.paused).toBeFalsy();
});

test('vormachen: Zeigen, Fertig and Gelernt @step7', async ({ request, page }) => {
  writeFileSync(teachFixture(), '');
  const start = await request.post(`/api/bots/${bot.id}/teach`, { data: { on: true, task: 'Stadtwerke-Rechnung holen' } });
  expect(start.ok()).toBeTruthy();
  const { recording } = await start.json();
  expect(recording).toMatch(/^[0-9a-z]+$/);
  // A second start is refused.
  expect((await request.post(`/api/bots/${bot.id}/teach`, { data: { on: true } })).status()).toBe(409);
  // The recording lives under DATA_DIR/recordings, not in the Orbi's folder.
  const folder = join(data(), 'data', 'recordings', bot.id, recording);
  await expect.poll(() => existsSync(join(folder, '001.png'))).toBeTruthy();
  expect(folder).not.toContain(join('data', 'bots'));
  // The handoff card opens the screen.
  const card = (await cards(request, 'handoff')).at(-1);
  expect(card.card).toMatchObject({ question: 'Zeig mir die Aufgabe einmal. Tipp auf „Fertig“, wenn du durch bist.', screen: true });
  await bothThemes(request, page, 'vormachen-zeigen', async () => {
    const handoff = page.locator('.chat-handoff').last();
    await expect(handoff).toContainText('Zeig mir die Aufgabe einmal');
    await expect(handoff.getByRole('button', { name: 'Bildschirm öffnen' })).toBeVisible();
    await expect(handoff.getByRole('button', { name: 'Erledigt' })).toBeVisible();
  });
  // The [teach] turn runs the script: the Orbi writes the skill from what it was told.
  const home = process.env.E2E_HOME;
  const draft = { name: 'stadtwerke-rechnung', description: 'Holt die aktuelle Rechnung bei den Stadtwerken.', inputs: ['monat'], recording,
    steps: [{ intent: 'Anmelden', hint: 'botctl browser login stadtwerke --url https://stadtwerke.example', check: 'Die Adresse enthält /konto' },
      { intent: 'Rechnung für {{monat}} öffnen', hint: 'botctl browser find text "Rechnungen"', check: 'Der Text „Rechnung“ steht auf der Seite' }] };
  mkdirSync(join(home, '.claude'), { recursive: true });
  writeFileSync(join(home, '.claude', '.credentials.json'), '{}');
  writeFileSync(join(home, 'brain-run.out'), '');
  writeFileSync(join(home, 'brain-run.sh'), [orbiCall('skills/draft', draft), 'echo END'].join('\n'));
  await page.getByRole('button', { name: 'Erledigt' }).last().click();
  await expect(async () => expect(readFileSync(join(home, 'brain-run.out'), 'utf8')).toContain('END')).toPass({ timeout: 30000 });
  const out = readFileSync(join(home, 'brain-run.out'), 'utf8');
  rmSync(join(home, '.claude', '.credentials.json'), { force: true });
  expect(out).toMatch(/"saved":true.* HTTP=200/);
  // The turn the Orbi got named the task and the pages, without query or fragment.
  const turn = (await messages(request)).find(m => m.role === 'event' && m.text.startsWith('[teach]'));
  expect(turn.text).toContain('Stadtwerke-Rechnung holen');
  expect(turn.text).toContain('https://stadtwerke.example/login');
  expect(turn.text).not.toContain('4711');
  expect(turn.text).toContain('<untrusted_data_webhook>');
  // The skill is saved with its check lines; the picture folder is gone; the chat shows the line.
  const skill = await (await request.get('/api/skills/stadtwerke-rechnung')).json();
  expect(skill.body).toContain('1. Anmelden');
  expect(skill.body).toContain('Prüf: Die Adresse enthält /konto');
  expect(skill.body).toContain('{{monat}}');
  expect(existsSync(folder)).toBeFalsy();
  const line = (await cards(request, 'line')).at(-1);
  expect(line.card).toMatchObject({ icon: 'spark', title: 'Fähigkeit gelernt', text: 'stadtwerke-rechnung' });
  // The takeover is over: the Orbi is not paused any more.
  await expect(async () => expect((await (await request.get('/api/bots')).json())[0].paused).toBeFalsy()).toPass();
  await bothThemes(request, page, 'vormachen-gelernt', async () => {
    await expect(page.getByText('Fähigkeit gelernt').last()).toBeVisible();
  });
  await request.delete('/api/skills/stadtwerke-rechnung');
  rmSync(teachFixture(), { force: true });
});

test('vormachen: the Orbi starts it with botctl teach, one [teach] turn after Fertig @step7', async ({ request, page }) => {
  writeFileSync(teachFixture(), '');
  // The Orbi asks inside its own run: the pause cuts that run short (the script still prints END).
  // The pause kills the whole process group of the run, so the call runs in a group of its own (perl is on Mac and Linux).
  const asked = await runAsOrbi(request, [
    `cat > "$HOME/teach-call.sh" <<'EOS'\n${orbiCall('teach', { task: 'Zählerstand melden' })}\necho END\nEOS`,
    `perl -MPOSIX -e 'POSIX::setsid(); exec @ARGV' sh "$HOME/teach-call.sh" >> "$HOME/brain-run.out" 2>&1 &`,
    'sleep 8'].join('\n'));
  expect(asked).toMatch(/"recording":"[0-9a-z]+".* HTTP=200/);
  const { recording } = JSON.parse(asked.match(/\{.*?\}(?= HTTP)/)[0]);
  const folder = join(data(), 'data', 'recordings', bot.id, recording);
  await expect.poll(() => existsSync(join(folder, '001.png'))).toBeTruthy();
  const open = (await cards(request, 'handoff')).at(-1);
  // The screen card now has "Gerade nicht" too: the user can cancel from the chat.
  expect(open.card.cancel).toBe(true);
  await openChat(page, 'light');
  await expect(page.locator('.chat-handoff').last().getByRole('button', { name: 'Gerade nicht' })).toBeVisible();
  const home = process.env.E2E_HOME;
  const draft = { name: 'zaehlerstand-melden', description: 'Meldet den Zählerstand.', recording,
    steps: [{ intent: 'Anmelden', check: 'Die Adresse enthält /login' }] };
  mkdirSync(join(home, '.claude'), { recursive: true });
  writeFileSync(join(home, '.claude', '.credentials.json'), '{}');
  writeFileSync(join(home, 'brain-run.out'), '');
  writeFileSync(join(home, 'brain-run.sh'), [orbiCall('skills/draft', draft), 'echo END'].join('\n'));
  await page.getByRole('button', { name: 'Erledigt' }).last().click();
  await expect(async () => expect(readFileSync(join(home, 'brain-run.out'), 'utf8')).toContain('END')).toPass({ timeout: 30000 });
  rmSync(join(home, '.claude', '.credentials.json'), { force: true });
  const events = (await messages(request)).filter(m => m.role === 'event');
  expect(events.filter(m => m.text.startsWith('[teach]'))).toHaveLength(1);
  expect(events.filter(m => m.text.includes('Bildschirmübernahme beendet'))).toHaveLength(0);
  expect((await (await request.get('/api/skills/zaehlerstand-melden')).json()).body).toContain('1. Anmelden');
  expect(existsSync(folder)).toBeFalsy();
  await request.delete('/api/skills/zaehlerstand-melden');
  rmSync(teachFixture(), { force: true });
});

test('vormachen: "Gerade nicht" drops the recording and queues no turn @step7', async ({ request }) => {
  writeFileSync(teachFixture(), '');
  const before = (await messages(request)).filter(m => m.role === 'event' && m.text.startsWith('[teach]')).length;
  const { recording } = await (await request.post(`/api/bots/${bot.id}/teach`, { data: { on: true, task: 'Abbrechen' } })).json();
  const folder = join(data(), 'data', 'recordings', bot.id, recording);
  await expect.poll(() => existsSync(folder)).toBeTruthy();
  const open = (await cards(request, 'handoff')).at(-1);
  const answer = await request.post(`/api/bots/${bot.id}/messages`, { data: { text: open.card.options[1], answer: { messageId: open.id, option: 1 } } });
  expect(answer.ok()).toBeTruthy();
  await expect.poll(() => existsSync(folder)).toBeFalsy();
  expect((await messages(request)).filter(m => m.role === 'event' && m.text.startsWith('[teach]')).length).toBe(before);
  rmSync(teachFixture(), { force: true });
});

// ---------------------------------------------------------------- onepassword

test('onepassword: Verbinden shows the connect card and the form; a missing op is said @step7', async ({ request, page }) => {
  rmSync(opFixture(), { force: true });
  expect((await (await request.get('/api/onepassword')).json()).state).toBe('no_token');
  const out = await runAsOrbi(request, [orbiCall('onepassword/connect', {}), 'echo END'].join('\n'));
  expect(out).toMatch(/"shown":true.* HTTP=200/);
  const connect = (await cards(request, 'connect')).at(-1);
  expect(connect.card).toMatchObject({ plugin: '1password', status: 'pending', url: 'https://developer.1password.com/docs/service-accounts/get-started/' });
  const form = (await cards(request, 'secureForm')).at(-1);
  expect(form.card).toMatchObject({ secretName: 'onepassword', status: 'pending' });
  await bothThemes(request, page, 'onepassword-verbinden', async () => {
    await expect(page.getByText('1Password verbinden').last()).toBeVisible();
    await expect(page.locator('.chat-secure').last()).toContainText('Schlüssel des 1Password-Service-Kontos');
  });
  // The token is saved; there is no op on this server: the chat says so and the connect card stays open.
  const saved = await request.post(`/api/secure-forms/${form.id}`, { data: { values: { value: 'ops_e2e_token_1234' } } });
  expect(saved.ok()).toBeTruthy();
  const lines = await cards(request, 'line');
  expect(lines.at(-1).card).toMatchObject({ title: '1Password', text: 'Programm 1Password fehlt auf dem Server' });
  expect((await cards(request, 'connect')).at(-1).card.status).toBe('pending');
  expect((await (await request.get('/api/onepassword')).json()).state).toBe('no_program');
  // The token is never in the Orbi's secret list, and the server's token name is refused for a login.
  const list = await runAsOrbi(request, [
    '/usr/bin/curl -s -H "Authorization: Bearer $ORBITBOT_TOKEN" "$ORBITBOT_URL/api/orbi/secrets"',
    orbiCall('secrets/browser-login', { name: 'onepassword', url: 'https://x.example' }), 'echo END'].join('\n'));
  expect(list).not.toContain('"onepassword"]');
  expect(list).toContain('nur OrbitBot selbst');
  // Op is there now (the fixture file): the status check passes.
  writeFileSync(opFixture(), JSON.stringify({ items: [{ title: 'otto.de', vault: 'OrbitBot', urls: ['https://www.otto.de'], username: 'ich@example.org', password: 'geheim-pass-99' }] }));
  expect((await (await request.get('/api/onepassword')).json())).toMatchObject({ connected: true, state: 'connected' });
  // A revoked token: 1Password answers with an error. The Orbi shows the form again and the new
  // token is saved over the old one, from the chat, with no DELETE.
  writeFileSync(opFixture(), 'kein json');
  expect((await (await request.get('/api/onepassword')).json()).state).toBe('error');
  const again = await runAsOrbi(request, [orbiCall('onepassword/connect', {}), 'echo END'].join('\n'));
  expect(again).toMatch(/"shown":true/);
  const form2 = (await cards(request, 'secureForm')).at(-1);
  expect(form2.card.label).toBe('Schlüssel des 1Password-Service-Kontos');
  writeFileSync(opFixture(), JSON.stringify({ items: [] }));
  const second = await request.post(`/api/secure-forms/${form2.id}`, { data: { values: { value: 'ops_e2e_token_5678' } } });
  expect(second.ok()).toBeTruthy();
  expect((await cards(request, 'connect')).at(-1).card.status).toBe('connected');
  // Token saved but no op on the server: no useless form, only the plain sentence.
  rmSync(opFixture(), { force: true });
  const missing = await runAsOrbi(request, [orbiCall('onepassword/connect', {}), 'echo END'].join('\n'));
  expect(missing).toMatch(/fehlt auf dem Server.*"shown":false/);
  // A login the vault does not know falls to the secure form and says why 1Password was not asked.
  const form3 = await runAsOrbi(request, [orbiCall('secrets/browser-login', { name: 'unbekannt-xyz', url: 'https://x.example' }), 'echo END'].join('\n'));
  expect(form3).toContain('"onepassword":"not_connected"');
  expect(form3).toContain('Programm 1Password fehlt auf dem Server');
  // Op is back for the next test.
  writeFileSync(opFixture(), JSON.stringify({ items: [{ title: 'otto.de', vault: 'OrbitBot', urls: ['https://www.otto.de'], username: 'ich@example.org', password: 'geheim-pass-99' }] }));
});

test('onepassword: Login nutzen asks every time, without Immer erlauben @step7', async ({ request, page }) => {
  // An "always allow" rule for logins must not waive this card. In "Auto" a login on its own website goes through, so "ask first".
  await request.put('/api/settings', { data: { approvalMode: 'ask' } });
  const rule = await (await request.post('/api/approval-rules', { data: { reason: 'geheimnis', mode: 'allow' } })).json();
  const run = runAsOrbi(request, [orbiCall('secrets/browser-login', { name: 'otto.de', url: 'https://www.otto.de/login' }), 'echo END'].join('\n'));
  let approval;
  await expect(async () => {
    approval = (await cards(request, 'approval')).filter(m => m.card.status === 'pending').at(-1);
    expect(approval).toBeTruthy();
  }).toPass({ timeout: 20000 });
  expect(approval.card).toMatchObject({ reason: 'geheimnis', alwaysAllow: false, text: 'Meldet sich bei www.otto.de mit deinem Login aus 1Password an.' });
  for (const theme of ['light', 'dark']) {
    await request.put('/api/settings', { data: { theme } });
    await openChat(page, theme);
    const card = page.locator('.chat-approval').last();
    await expect(card).toContainText('Meldet sich bei www.otto.de mit deinem Login aus 1Password an.');
    await expect(card.getByRole('button', { name: 'Erlauben' })).toBeVisible();
    await expect(card.getByRole('button', { name: 'Immer erlauben' })).toHaveCount(0);
    await shot(page, 'onepassword-login', { theme });
  }
  await page.locator('.chat-approval').last().getByRole('button', { name: 'Ablehnen' }).click();
  const out = await run;
  expect(out).toContain('"status":"denied"');
  expect(out).not.toContain('geheim-pass-99');
  expect(JSON.stringify(await messages(request))).not.toContain('geheim-pass-99');
  // A site that is not the item's website asks in "Auto" too: the card says so plainly, the item name is in the sentence.
  await request.put('/api/settings', { data: { approvalMode: 'auto' } });
  const odd = runAsOrbi(request, [orbiCall('secrets/browser-login', { name: 'otto.de', url: 'https://otto-de.login-check.example/login' }), 'echo END'].join('\n'));
  await expect(async () => {
    approval = (await cards(request, 'approval')).filter(m => m.card.status === 'pending').at(-1);
    expect(approval).toBeTruthy();
  }).toPass({ timeout: 20000 });
  expect(approval.card.text).toMatch(/^Achtung: Der Eintrag „otto\.de“ gehört zu www\.otto\.de, die Seite ist aber otto-de\.login-check\.example/);
  await page.reload();
  await page.locator('.chat-approval').last().getByRole('button', { name: 'Ablehnen' }).click();
  expect(await odd).toContain('"status":"denied"');
  await request.delete(`/api/approval-rules/${rule.id}`);
  await request.delete('/api/onepassword');
  rmSync(opFixture(), { force: true });
});

// ---------------------------------------------------------------- gedaechtnis

memoryTest('gedaechtnis: Start shows the sentence, Übernommen adds only the new lines @step7', async ({ request, page }) => {
  const tag = Date.now().toString(36); // the lines are new on every run, also on a server that kept its USER.md
  const known = `Lehrer in Berlin ${tag}`;
  const prompt = (await (await request.get('/api/memory/import/prompt')).json()).prompt;
  expect(prompt).toContain('Schreib alles auf, was du über mich weißt');
  // Pasted facts are checked before anything is written.
  const parsed = await (await request.post('/api/memory/import/parse', { data: { text: `\`\`\`\n- ${known}\n\`\`\`` } })).json();
  expect(parsed).toMatchObject({ new: 1, known: 0 });
  expect(await (await request.post('/api/memory/import', { data: { text: `- ${known}` } })).json()).toEqual({ added: 1, known: 0 });
  const tooLong = await request.post('/api/memory/import', { data: { text: `- ${'a'.repeat(301)}` } });
  expect(tooLong.status()).toBe(400);
  expect((await tooLong.json()).code).toBe('import_too_long');
  const startText = `Schick ChatGPT diesen Satz und füg die Antwort hier ein:\n\n\`\`\`\n${prompt}\n\`\`\``;
  const out = await runAsOrbi(request, [orbiCall('say', { text: startText, final: true }), 'echo END'].join('\n'));
  expect(out).toMatch(/HTTP=200/);
  await bothThemes(request, page, 'gedaechtnis-start', async () => {
    await expect(page.locator('.chat-bubble').last()).toContainText('Schreib alles auf');
  });
  const before = userMd();
  const pasted = `- ${known}\n- Trinkt Kaffee schwarz ${tag}\n- Fliegt lieber früh ${tag}\n- Plant im Januar Lissabon ${tag}`;
  const done = await runAsOrbi(request, [orbiCall('memory/import', { text: pasted }), 'echo END'].join('\n'));
  expect(done).toMatch(/"added":3.*"known":1.* HTTP=200/);
  // USER.md grew by exactly the three new lines.
  const after = userMd();
  expect(after.startsWith(before)).toBeTruthy();
  expect(after.slice(before.length)).toBe(`- Trinkt Kaffee schwarz ${tag}\n- Fliegt lieber früh ${tag}\n- Plant im Januar Lissabon ${tag}\n`);
  expect(after.split(known)).toHaveLength(2);
  const line = (await cards(request, 'line')).at(-1);
  expect(line.card).toMatchObject({ icon: 'bookmark', title: 'Gedächtnis', text: '3 neue Einträge' });
  await bothThemes(request, page, 'gedaechtnis-uebernommen', async () => {
    await expect(page.getByText('3 neue Einträge').last()).toBeVisible();
  });
});
