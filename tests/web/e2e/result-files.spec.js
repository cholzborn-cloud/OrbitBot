import { execFileSync } from 'node:child_process';
import { mkdirSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, test } from '@playwright/test';
import { orbiCall, runAsOrbi } from './helpers/orbi.js';

// Files an Orbi made become cards (ADR 43): one on a stand-in Mac (a card that points at the original), one in the
// Orbi's own folder (a copy). SHOTS_DIR saves screenshots. The stand-in Mac runs zsh, so this needs macOS.
test.skip(process.platform !== 'darwin', 'the stand-in Mac runs the macOS script');

const FOLDER = 'Documents/Schule/Aktuell /26:27';
const NAME = 'Handyverbot Pro und Contra.pptx';
let mac, socket, bot, home, slow = 0; // milliseconds the stand-in Mac takes to look at the slow file

test.beforeAll(async ({ request }, info) => {
  await request.put('/api/settings', { data: { setupDone: true, language: 'de' } });
  [bot] = await (await request.get('/api/bots')).json();
  await request.delete(`/api/bots/${bot.id}/messages`);
  // Other specs share this server: their files must not stand under Files here.
  for (const file of await (await request.get(`/api/bots/${bot.id}/attachments`)).json()) await request.delete(`/api/attachments/${file.id}`);
  // Short paths: a socket path holds about 100 bytes, and the home must not lie in a hidden folder.
  home = execFileSync('/bin/realpath', [tmpdir()]).toString().trim() + `/ob-mac-${info.project.name}-${process.pid}`;
  mkdirSync(join(home, FOLDER), { recursive: true });
  socket = `/tmp/ob-rf-${process.pid}-${info.project.name}.sock`;
  rmSync(socket, { force: true });
  mac = createServer((req, res) => {
    let body = '';
    req.on('data', part => { body += part; });
    req.on('end', () => {
      let answer = { name: 'Test-Mac' };
      if (req.url === '/mac/run') {
        const { command } = JSON.parse(body);
        if (command.startsWith('ls ')) writeFileSync(join(home, FOLDER, NAME), 'slides');
        if (command.startsWith('ls ')) writeFileSync(join(home, 'Documents', 'Spaeter.pdf'), 'late');
        let stdout = '', exitCode = 0;
        try { stdout = execFileSync('/bin/zsh', ['-f', '-c', command], { env: { HOME: home }, cwd: home }).toString(); } catch (error) { exitCode = error.status ?? 1; }
        answer = { exitCode, stdout };
      }
      const sent = Buffer.from(JSON.stringify(answer));
      const answered = () => { res.writeHead(200, { 'content-type': 'application/json', 'content-length': sent.length }); res.end(sent); };
      setTimeout(answered, slow && body.includes('Spaeter.pdf') ? slow : 0);
    });
  });
  await new Promise(resolve => mac.listen(socket, resolve));
  mkdirSync(join(process.env.E2E_DATA, 'mac'), { recursive: true });
  symlinkSync(socket, join(process.env.E2E_DATA, 'mac', 'm.sock'));
});
test.afterAll(async ({ request }) => {
  mac?.close();
  rmSync(join(process.env.E2E_DATA, 'mac', 'm.sock'), { force: true });
  rmSync(socket, { force: true });
  rmSync(home, { recursive: true, force: true });
  await request.delete(`/api/bots/${bot.id}/messages`);
  await request.put('/api/settings', { data: { theme: 'system' } });
});

test.describe.configure({ timeout: 90_000 });
const files = async request => (await (await request.get(`/api/bots/${bot.id}/attachments`)).json());

test('a new file on the Mac and one of the Orbi become cards and stand under Files', async ({ page, request }) => {
  const path = `~/${FOLDER}/${NAME}`;
  const text = `Fertig.\n\n[${NAME}](datei:${path})\n\nDie Zahlen dazu stehen in \`zahlen.csv\`. Nur erwähnt: \`/Users/x/alt.pdf\`.`;
  const out = await runAsOrbi(request, [
    orbiCall('mac/run', { command: 'ls ~/Documents', why: 'Ordner ansehen' }),
    'printf "a;b\\n1;2\\n" > zahlen.csv',
    orbiCall('say', { text, final: true }),
    'echo END',
  ].join('\n'));
  expect(out).not.toContain('HTTP=4');
  await expect(async () => expect((await files(request)).map(file => file.name).sort()).toEqual([NAME, 'zahlen.csv'])).toPass();
  const onMac = (await files(request)).find(file => file.name === NAME);
  expect(onMac.onlyOnMac).toBe(true);
  expect(onMac.macPath).toBe(join(home, FOLDER, NAME));
  expect((await request.get(`/api/attachments/${onMac.id}`)).status()).toBe(409);
  expect((await (await request.get(`/api/attachments/${onMac.id}/original`)).json()).path).toBe(onMac.macPath);

  const loaded = [];
  page.on('request', sent => { if (sent.url().includes(`/api/attachments/${onMac.id}`)) loaded.push(sent.url()); });
  for (const theme of ['light', 'dark']) {
    await request.put('/api/settings', { data: { theme } });
    await page.goto(`/#bot=${bot.id}`);
    await expect(page.locator('#connection')).toHaveText(/Live/);
    const card = page.locator('#chatColumn a.chat-card', { hasText: NAME });
    await expect(card).toHaveCount(1);
    await expect(card).toContainText('auf deinem Mac');
    // A copy saves from its card; a file that only lies on the Mac has nothing to save.
    await expect(page.locator('#chatColumn a.chat-doc-save')).toHaveCount(1);
    await expect(page.locator('#chatColumn a.chat-doc-save')).toHaveAttribute('download', 'zahlen.csv');
    // The chip of the card is gone; a file that is only mentioned stays a chip.
    await expect(page.locator('#chatColumn [data-slot="markdown-path"]', { hasText: 'Handyverbot' })).toHaveCount(0);
    await expect(page.locator('#chatColumn [data-slot="markdown-path"]', { hasText: 'alt.pdf' })).toHaveCount(1);
    await card.click();
    await expect(page.getByText('Diese Datei liegt auf deinem Mac.')).toBeVisible();
    if (process.env.SHOTS_DIR) await page.screenshot({ path: join(process.env.SHOTS_DIR, `browser-${theme}.png`) });
  }
  expect(loaded).toEqual([]);
  const saved = page.waitForEvent('download');
  await page.locator('#chatColumn a.chat-doc-save').click();
  expect((await saved).suggestedFilename()).toBe('zahlen.csv');

  // In the Mac app the same card opens the original: only the id goes to the app.
  await page.addInitScript(() => {
    window.__calls = [];
    window.__TAURI__ = { core: { invoke: async (command, args) => { window.__calls.push([command, args]); return command === 'file_original' ? { revealed: false } : null; } }, event: { listen: async () => () => {} } };
  });
  await page.reload();
  await page.locator('#chatColumn a.chat-card', { hasText: NAME }).click();
  await expect.poll(() => page.evaluate(() => window.__calls.filter(call => call[0] === 'file_original'))).toEqual([['file_original', { id: onMac.id, reveal: false }]]);
  if (!process.env.SHOTS_DIR) return;
  // The chip menu and Files, in English.
  await request.delete(`/api/bots/${bot.id}/messages`);
  await request.put('/api/settings', { data: { language: 'en', theme: 'light' } });
  await runAsOrbi(request, [orbiCall('say', { text: `The sheet is in \`${onMac.macPath}\` again.`, final: true }), 'echo END'].join('\n'));
  await page.reload();
  await page.locator('#chatColumn [data-slot="markdown-path"]').first().click({ timeout: 5000 }).catch(() => {});
  await page.screenshot({ path: join(process.env.SHOTS_DIR, 'english-mentioned-chip.png') });
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Orbi', exact: true }).last().click({ timeout: 5000 });
  await page.getByRole('tab', { name: 'Files' }).click({ timeout: 5000 });
  await expect(page.locator('#orbFiles')).toContainText('Handyverbot');
  await page.waitForTimeout(800); // the panel has finished sliding in
  await page.screenshot({ path: join(process.env.SHOTS_DIR, 'files-panel.png') });
  await request.put('/api/settings', { data: { language: 'de' } });
});

// Where every block of the chat stands, from the top of the chat (scrolling aside).
const blocks = page => page.locator('#chatColumn > *').evaluateAll(nodes => nodes.map(node => [node.textContent.trim().slice(0, 40), Math.round(node.offsetTop), Math.round(node.offsetHeight)]));

test('a card that arrives late never moves what the user reads', async ({ page, request }) => {
  await request.delete(`/api/bots/${bot.id}/messages`);
  slow = 9000;
  await runAsOrbi(request, [
    orbiCall('mac/run', { command: 'ls ~/Documents', why: 'Ordner ansehen' }),
    orbiCall('say', { text: 'Fertig: `~/Documents/Spaeter.pdf`', final: true }),
    'echo END',
  ].join('\n'));
  // The user writes on: now something stands below the answer.
  await request.post(`/api/bots/${bot.id}/messages`, { data: { text: 'danke dir' } });
  await page.goto(`/#bot=${bot.id}`);
  await expect(page.locator('#connection')).toHaveText(/Live/);
  await expect(page.locator('#chatColumn')).toContainText('danke dir');
  await expect(page.locator('#chatColumn')).toContainText('nicht angemeldet');
  await expect(page.locator('#chatColumn a.chat-card')).toHaveCount(0);
  await expect(page.locator('#chatColumn .chat-live')).toHaveCount(0); // the line of the ended run is gone
  const before = await blocks(page);
  await expect(page.locator('#chatColumn a.chat-card', { hasText: 'Spaeter.pdf' })).toHaveCount(1, { timeout: 20000 });
  const after = await blocks(page);
  expect(after.slice(0, before.length)).toEqual(before);
  expect(after.length).toBeGreaterThan(before.length);
});
