import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from './helpers/remote.js';
import { shot } from './helpers/shots.js';

// Vormachen on a REAL Orbi container (ADR 29, W1-LEARN "Done when"): the handoff card of a lesson opens the live noVNC screen
// of the container, and "Fertig" ends the lesson and queues the [teach] turn. The other teach checks (step7-learn.spec.js)
// use the stand-in that works without a container; this one needs `COMPUTER=docker` with the browser on, so it skips
// everywhere else (local runs, test instance mode D). The Orbi's model is the fake `claude` that the instance image carries
// (docker-proofs.md, section 2): it runs the script left in the Orbi's own HOME and needs no credentials.
//
//   ORBITBOT_TEST_URL=http://127.0.0.1:7471 ORBITBOT_TEST_PASSWORD=... STEP7_SSH=... STEP7_SSH_AS=... STEP7_VAR=/var/lib/orbitbot-step7e \
//     npx playwright test -c tests/web/live/step7.config.js step7-teach-docker --project=light
// Shots: tests/web/gallery/shots/step7/{light,dark}/accept-vormachen-docker.png (both themes in the one run).

test.describe.configure({ mode: 'serial' });

const data = () => process.env.E2E_DATA;
let bot;
/** The curl line of an Orbi route. In a container ORBITBOT_URL is the unix socket of the server (`unix:/run/...`), so the call goes through it. */
const orbiCall = (route, body) => `/usr/bin/curl -s -w ' HTTP=%{http_code}\\n' --unix-socket "\${ORBITBOT_URL#unix:}" -X POST -H "Authorization: Bearer $ORBITBOT_TOKEN" -H 'Content-Type: application/json' -d '${JSON.stringify(body).replaceAll("'", "'\\''")}' "http://orbitbot/api/orbi/${route}"`;

test.beforeAll(async ({ request }) => {
  await request.put('/api/settings', { data: { setupDone: true } });
  [bot] = await (await request.get('/api/bots')).json();
  if (bot.takeover) await request.post(`/api/bots/${bot.id}/teach`, { data: { on: false } });
  await request.post(`/api/bots/${bot.id}/pause`, { data: { paused: false } });
});
test.afterAll(async ({ request }) => { await request.put('/api/settings', { data: { theme: 'system' } }); });

test('vormachen in docker mode: the screen card opens the live screen of the Orbi container @step7', async ({ request, page }, testInfo) => {
  test.skip(testInfo.project.name !== 'light', 'one run takes both shots (it flips the theme itself)');
  const state = await (await request.get('/api/state')).json();
  test.skip(state.computer !== 'docker' || !state.browser, 'needs COMPUTER=docker with the browser on (test instance mode S)');
  test.skip(!data(), 'E2E_DATA (STEP7_VAR and STEP7_SSH) is needed to read the recording and to leave the Orbi its script');
  await request.delete(`/api/bots/${bot.id}/messages`);
  const home = join(data(), 'data', 'bots', bot.id, 'home');

  // 1. Start the lesson: the browser opens headed on the container's display, the Orbi is taken over for the user.
  const start = await request.post(`/api/bots/${bot.id}/teach`, { data: { on: true, task: 'Stadtwerke-Rechnung holen' } });
  expect(start.status(), await start.text()).toBe(200);
  const { recording } = await start.json();
  const folder = join(data(), 'data', 'recordings', bot.id, recording);
  // The server samples the page address and one screenshot every 5 seconds, outside what the container mounts.
  await expect.poll(() => existsSync(join(folder, '001.png')), { timeout: 40000 }).toBeTruthy();
  expect(folder).not.toContain(join('data', 'bots'));
  expect((await (await request.get('/api/bots')).json())[0]).toMatchObject({ takeover: true, paused: true });

  // 2. The card in the chat; "Bildschirm öffnen" opens the dialog with the live noVNC screen.
  const sockets = [];
  page.on('websocket', socket => sockets.push(socket));
  await page.emulateMedia({ colorScheme: 'light' });
  await request.put('/api/settings', { data: { theme: 'light' } });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  const card = page.locator('.chat-handoff').last();
  await expect(card).toContainText('Zeig mir die Aufgabe einmal');
  await card.getByRole('button', { name: 'Bildschirm öffnen' }).click();
  const dialog = page.locator('.oo-computer-dialog');
  await expect(dialog).toBeVisible();
  await expect(page.locator('#screen')).toHaveAttribute('data-state', 'live', { timeout: 30000 });
  await expect(page.locator('#screen canvas')).toBeVisible();
  await expect(page.locator('#pcState')).toContainText('Du steuerst');
  // It is the container's screen: a websocket to this Orbi's screen route that carried frames, and a canvas that is not one flat colour.
  const screen = sockets.find(socket => socket.url().endsWith(`/api/bots/${bot.id}/screen`));
  expect(screen, 'a websocket to /api/bots/<id>/screen').toBeTruthy();
  const paint = () => page.locator('#screen canvas').evaluate(element => {
    const { width, height } = element;
    const pixels = element.getContext('2d').getImageData(0, 0, width, height).data;
    const seen = new Set();
    for (let i = 0; i < pixels.length; i += 4 * 97) seen.add((pixels[i] << 16) | (pixels[i + 1] << 8) | pixels[i + 2]);
    return { width, height, colours: seen.size };
  });
  await expect.poll(async () => (await paint()).colours, { timeout: 20000 }).toBeGreaterThan(1); // frames arrive after the connect
  const canvas = await paint();
  expect(canvas.width).toBeGreaterThan(300);
  expect(canvas.colours).toBeGreaterThan(1);
  console.log(`noVNC canvas ${canvas.width}x${canvas.height}, ${canvas.colours} distinct colours; websocket ${new URL(screen.url()).pathname}`);
  await page.waitForTimeout(1500); // the first frames settle
  for (const theme of ['light', 'dark']) {
    await page.evaluate(value => { document.documentElement.dataset.theme = value; }, theme);
    await page.waitForTimeout(200);
    await shot(page, 'accept-vormachen-docker', { theme });
  }

  // 3. "Zurückgeben" in the dialog ends the lesson like "Fertig": one [teach] turn runs in the container, the skill is learned.
  mkdirSync(join(home, '.claude'), { recursive: true });
  writeFileSync(join(home, '.claude', '.credentials.json'), '{}');
  writeFileSync(join(home, 'brain-run.out'), '');
  const draft = { name: 'stadtwerke-rechnung-docker', description: 'Holt die aktuelle Rechnung bei den Stadtwerken.', inputs: ['monat'], recording,
    steps: [{ intent: 'Anmelden', hint: 'botctl browser login stadtwerke --url https://stadtwerke.example', check: 'Die Adresse enthält /konto' },
      { intent: 'Rechnung für {{monat}} öffnen', hint: 'botctl browser find text "Rechnungen"', check: 'Der Text „Rechnung“ steht auf der Seite' }] };
  writeFileSync(join(home, 'brain-run.sh'), [`echo "START uid=$(id -u) home=$HOME"`, orbiCall('skills/draft', draft), 'echo END'].join('\n'));
  await page.locator('#finishTakeover').click();
  await expect(async () => expect(readFileSync(join(home, 'brain-run.out'), 'utf8')).toContain('END')).toPass({ timeout: 40000 });
  const out = readFileSync(join(home, 'brain-run.out'), 'utf8');
  rmSync(join(home, '.claude', '.credentials.json'), { force: true });
  console.log(out.trim());
  expect(out).toMatch(/START uid=1000 /);
  expect(out).toMatch(/"saved":true.* HTTP=200/);
  const turn = (await (await request.get(`/api/bots/${bot.id}/messages`)).json()).find(m => m.role === 'event' && m.text.startsWith('[teach]'));
  expect(turn.text).toContain('Stadtwerke-Rechnung holen');
  expect(turn.text).toContain('<untrusted_data_webhook>');
  const skill = await (await request.get('/api/skills/stadtwerke-rechnung-docker')).json();
  expect(skill.body).toContain('Prüf: Die Adresse enthält /konto');
  expect(existsSync(folder)).toBeFalsy(); // the recording is deleted after the decision
  await expect(async () => expect((await (await request.get('/api/bots')).json())[0].paused).toBeFalsy()).toPass();
  await request.delete('/api/skills/stadtwerke-rechnung-docker');
});
